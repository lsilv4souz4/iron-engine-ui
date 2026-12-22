//! The drag session ([`iron_engine_core::core::drag_drop`]) across the
//! windows of the app.
//!
//! The window that holds the source keeps the pointer while the button is
//! down, so its events drive the whole drag. When the pointer is over
//! another window of the app, that window's tree is asked instead of the
//! source's: it gets `DragOver`, `DragEnter`, `DragLeave` and `Drop`, and it
//! paints the preview. Platforms that cannot say which window is under a
//! screen point (the capability behind the native panel drag) keep the drag
//! inside the source's window.
//!
//! Sessions the host drives itself (no source widget: the handle of a panel
//! window, files of the operating system) are routed with the same
//! [`route`], with no source window. The rules that end a session are the
//! session's, whatever started it ([`WinitApp::drag_window_deactivated`]):
//! a window that loses the focus or is hidden cancels the drag it routes,
//! and the target it holds leaves.

use super::*;
use iron_engine_core::core::drag_drop::{self, DragMode};
use iron_engine_core::layout::engine::LayoutBoxes;

/// The input state of one window, borrowed for one step of the drag.
pub(super) struct DragTree<'a> {
    pub id: WindowId,
    pub manager: &'a mut InteractionManager,
    pub root: &'a mut Box<dyn Widget>,
    pub hits: &'a [WidgetHitBox],
    pub boxes: &'a LayoutBoxes,
}

/// Where the pointer of the drag is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum DragPlace {
    /// Over the window that holds the source.
    Source,
    /// Over another window of the app, at this point of it.
    Window(WindowId, LogicalPoint),
    /// Over no window of the app.
    Outside,
}

/// What happened to the drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DragStep {
    /// The pointer moved.
    Move,
    /// The button was released.
    Release,
    /// The source's window is about to cancel the drag.
    Cancel,
}

/// Routes one step of the drag over the windows of the app, before the
/// source's window handles the event itself. Every window the pointer is not
/// over lets its target go; the window under the pointer is asked (and, on a
/// release, gets the drop). The source's manager is told whether the pointer
/// is elsewhere, so it asks nothing of its own tree meanwhile and ends the
/// session on its release, and whether it is over no window of the app (a
/// release there is `DragEnd::outside`). A session the host drives has no
/// `source`. Returns the windows that have to repaint.
pub(super) fn route(
    trees: &mut [DragTree<'_>],
    source: Option<WindowId>,
    place: DragPlace,
    step: DragStep,
) -> Vec<WindowId> {
    let over = match (step, place) {
        (DragStep::Cancel, _) => None,
        (_, DragPlace::Window(id, at)) => Some((id, at)),
        _ => None,
    };
    let mut repaint = Vec::new();
    // First the windows the pointer left, so a target never enters before
    // the previous one left.
    for tree in trees.iter_mut() {
        if over.is_some_and(|(id, _)| id == tree.id) {
            continue;
        }
        if Some(tree.id) == source {
            let elsewhere = step != DragStep::Cancel && place != DragPlace::Source;
            tree.manager.set_drag_elsewhere(elsewhere);
            tree.manager
                .set_drag_outside(step != DragStep::Cancel && place == DragPlace::Outside);
            if !elsewhere {
                continue;
            }
        }
        if tree.manager.drag_exit(tree.root, tree.boxes) {
            repaint.push(tree.id);
        }
    }
    if let Some((id, at)) = over {
        if let Some(tree) = trees
            .iter_mut()
            .find(|t| t.id == id && Some(t.id) != source)
        {
            if step == DragStep::Release {
                tree.manager
                    .drag_drop_at(at, tree.hits, tree.root, tree.boxes);
            } else {
                tree.manager.drag_over(at, tree.hits, tree.root, tree.boxes);
            }
            // The preview follows the pointer there.
            repaint.push(id);
        }
    }
    repaint
}

impl WinitApp {
    /// A window event while a drag session is active: when it belongs to the
    /// window that holds the source, the drag is routed over the other
    /// windows of the app first. The event then follows its usual path.
    pub(super) fn shared_drag_event(&mut self, id: WindowId, event: &WindowEvent) {
        if self.secondary_windows.is_empty() {
            // The last other window may have closed in the middle of a drag
            // that was over it: the pointer is back with the source's tree.
            self.interaction_manager.set_drag_elsewhere(false);
            return;
        }
        if !crate::native_queries::drag_supported()
            || drag_drop::drag_mode() != Some(DragMode::Pointer)
            || drag_drop::drag_hosted()
        {
            return;
        }
        let Some(source) = drag_drop::drag_source() else {
            return;
        };
        let holds = match self.secondary_windows.get(&id) {
            Some(window) => window.box_map.contains_key(&source),
            None => {
                self.window.as_ref().is_some_and(|w| w.id() == id)
                    && self.box_map.contains_key(&source)
            }
        };
        if !holds {
            return;
        }
        let step = match event {
            WindowEvent::CursorMoved { .. } => DragStep::Move,
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => DragStep::Release,
            WindowEvent::Focused(false)
            | WindowEvent::Destroyed
            | WindowEvent::CloseRequested
            | WindowEvent::Occluded(true) => DragStep::Cancel,
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && event.logical_key
                        == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) =>
            {
                DragStep::Cancel
            }
            _ => return,
        };
        let place = if step == DragStep::Cancel {
            DragPlace::Outside
        } else {
            self.drag_place(id, event)
        };
        self.route_drag(Some(id), place, step);
    }

    /// Routes one step of the drag over every window of the app (see
    /// [`route`]) and repaints the windows that changed.
    pub(super) fn route_drag(
        &mut self,
        source: Option<WindowId>,
        place: DragPlace,
        step: DragStep,
    ) {
        let main = self.main_drag_id();
        let mut trees = Vec::with_capacity(self.secondary_windows.len() + 1);
        if let Some(root) = &mut self.root_widget {
            trees.push(DragTree {
                id: main,
                manager: &mut self.interaction_manager,
                root,
                hits: &self.hit_boxes,
                boxes: &self.box_map,
            });
        }
        for window in self.secondary_windows.values_mut() {
            trees.push(DragTree {
                id: window.id,
                manager: &mut window.interaction_manager,
                root: &mut window.root_widget,
                hits: &window.hit_boxes,
                boxes: &window.box_map,
            });
        }
        let repaint = route(&mut trees, source, place, step);
        drop(trees);
        for id in repaint {
            self.redraw_window(id);
        }
    }

    /// The id the drag routing gives the main window's tree: its window's,
    /// or a stand-in while the tree has no window (a page or test host that
    /// drives the tree directly).
    pub(super) fn main_drag_id(&self) -> WindowId {
        self.window
            .as_ref()
            .map(|window| window.id())
            .unwrap_or_else(|| WindowId::from(u64::MAX))
    }

    /// Asks `id` (the main window or a secondary one) for a frame.
    pub(super) fn redraw_window(&self, id: WindowId) {
        if let Some(window) = self.secondary_windows.get(&id) {
            request_redraw(&window.window, &self.diagnostics);
        } else if let Some(window) = self.window.as_ref().filter(|w| w.id() == id) {
            request_redraw(window, &self.diagnostics);
        }
    }

    /// Session rule: `event` lost the focus of window `id` or hid it
    /// (minimised, occluded, closed). The drag that window routes is
    /// cancelled (its source hears `DragEnd { cancelled: true, .. }`) and the
    /// target it holds leaves; a panel window the host drags is cancelled
    /// when it is the one; files of the system leave a window that is
    /// hidden (they come from another app: its focus is not theirs).
    pub(super) fn drag_window_deactivated(&mut self, id: WindowId, event: &WindowEvent) {
        let hidden = matches!(
            event,
            WindowEvent::Destroyed | WindowEvent::CloseRequested | WindowEvent::Occluded(true)
        ) || matches!(event, WindowEvent::Resized(size) if size.width == 0 || size.height == 0);
        let focus_lost = matches!(event, WindowEvent::Focused(false));
        if !(hidden || focus_lost) || !drag_drop::drag_active() {
            return;
        }
        if self
            .native_drag
            .as_ref()
            .is_some_and(|drag| drag.source == id)
        {
            self.cancel_native_panel_drag();
            return;
        }
        if drag_drop::drag_hosted() {
            if hidden
                && self
                    .file_drag
                    .as_ref()
                    .is_some_and(|drag| drag.window == id)
            {
                self.cancel_file_drag();
            }
            return;
        }
        let changed = match self.secondary_windows.get_mut(&id) {
            Some(window) => window
                .interaction_manager
                .window_deactivated(&mut window.root_widget, &window.box_map),
            None => match (&self.window, &mut self.root_widget) {
                (Some(window), Some(root)) if window.id() == id => self
                    .interaction_manager
                    .window_deactivated(root, &self.box_map),
                _ => false,
            },
        };
        // The drag ended there: the other windows let their target go.
        if !drag_drop::drag_active() {
            self.route_drag(None, DragPlace::Outside, DragStep::Cancel);
        }
        if changed {
            self.redraw_window(id);
        }
    }

    /// The window of the app under `screen` (physical screen pixels), other
    /// than `skip`, and the point of it, or [`DragPlace::Outside`].
    pub(super) fn window_at_screen(&self, skip: Option<WindowId>, screen: [f64; 2]) -> DragPlace {
        let at = |window: &Window| {
            native_drag::native_window_at(window, screen)
                .then(|| native_drag::client_geometry(window)?.screen_to_logical(screen))
                .flatten()
        };
        if self.lifecycle.is_active()
            && self.surface.is_open()
            && self.layout_engine.stabilization.converged
        {
            if let Some(window) = self.window.as_ref().filter(|w| Some(w.id()) != skip) {
                if let Some(point) = at(window) {
                    return DragPlace::Window(window.id(), point);
                }
            }
        }
        self.secondary_windows
            .values()
            .filter(|window| {
                Some(window.id) != skip
                    && window.lifecycle.is_active()
                    && window.surface.is_open()
                    && window.layout_engine.stabilization.converged
            })
            .find_map(|window| at(&window.window).map(|point| DragPlace::Window(window.id, point)))
            .unwrap_or(DragPlace::Outside)
    }

    /// Which window of the app the pointer of the drag is over. Without a
    /// screen position the drag stays in the source's window.
    fn drag_place(&self, source: WindowId, event: &WindowEvent) -> DragPlace {
        let source_window = match self.secondary_windows.get(&source) {
            Some(window) => Some(window.window.as_ref()),
            None => self.window.as_deref(),
        };
        let Some(source_window) = source_window else {
            return DragPlace::Source;
        };
        let screen = match event {
            WindowEvent::CursorMoved { position, .. } => {
                native_drag::client_geometry(source_window).map(|geometry| {
                    [
                        geometry.origin[0] + position.x,
                        geometry.origin[1] + position.y,
                    ]
                })
            }
            _ => crate::native_queries::pointer_screen(),
        };
        let Some(screen) = screen.filter(|s| s.iter().all(|v| v.is_finite())) else {
            return DragPlace::Source;
        };
        if native_drag::native_window_at(source_window, screen) {
            return DragPlace::Source;
        }
        self.window_at_screen(Some(source), screen)
    }

    /// Session rule, at the idle point: a session the host drives that
    /// outlived its gesture ([`drag_drop::host_drag_stale`]: a pointer
    /// button of the app came and the host said nothing since) is
    /// cancelled. The files or the panel window that carried it let go of
    /// it; a stale session nothing of this host drives is ended here, every
    /// target of the app leaving first.
    pub(super) fn end_stale_host_drag(&mut self) {
        if !drag_drop::host_drag_stale() {
            return;
        }
        if self.file_drag.is_some() {
            self.cancel_file_drag();
        }
        if self.native_drag.is_some() && drag_drop::host_drag_stale() {
            self.cancel_native_panel_drag();
        }
        if drag_drop::host_drag_stale() {
            self.route_drag(None, DragPlace::Outside, DragStep::Cancel);
            drag_drop::end_host_drag();
        }
    }

    /// Session rule: a pointer drag routed by a window that lost the mouse
    /// capture (the system took the pointer: a dialog, another app) is
    /// cancelled. Platforms without capture queries keep it.
    pub(super) fn check_drag_capture(&mut self) {
        if !drag_drop::drag_active()
            || drag_drop::drag_hosted()
            || drag_drop::drag_mode() != Some(DragMode::Pointer)
            || iron_engine_core::js::events::pointer_is_touch()
        {
            return;
        }
        let routing = match self.window.as_ref() {
            Some(window) if self.interaction_manager.routes_drag() => Some(window.id()),
            _ => self
                .secondary_windows
                .values()
                .find(|window| window.interaction_manager.routes_drag())
                .map(|window| window.id),
        };
        let Some(id) = routing else {
            return;
        };
        let window = self
            .secondary_windows
            .get(&id)
            .map(|window| window.window.as_ref())
            .or(self.window.as_deref());
        if window.is_some_and(crate::native_queries::capture_ok) {
            return;
        }
        self.route_drag(Some(id), DragPlace::Outside, DragStep::Cancel);
        let cancelled = match self.secondary_windows.get_mut(&id) {
            Some(window) => window
                .interaction_manager
                .cancel_drag(&mut window.root_widget, &window.box_map),
            None => match &mut self.root_widget {
                Some(root) => self.interaction_manager.cancel_drag(root, &self.box_map),
                None => false,
            },
        };
        if cancelled {
            self.redraw_window(id);
        }
    }

    /// Moves the panels dropped on a workspace other than their own (see
    /// `iron_components::docking::host::PendingDockMove`), across windows
    /// too, with their live widgets.
    pub(super) fn apply_pending_dock_moves(&mut self) {
        use iron_components::docking::host::{
            apply_dock_move, find_workspace, take_dock_move_notice, take_pending_dock_move,
        };
        if !take_dock_move_notice() {
            return;
        }
        let mut moves = Vec::new();
        if let (Some(window), Some(root)) = (&self.window, &mut self.root_widget) {
            while let Some(request) = take_pending_dock_move(root.as_mut()) {
                moves.push((window.id(), request));
            }
        }
        for window in self.secondary_windows.values_mut() {
            while let Some(request) = take_pending_dock_move(window.root_widget.as_mut()) {
                moves.push((window.id, request));
            }
        }
        for (source, request) in moves {
            let target = request.landing.workspace;
            let destination = match (&self.window, &self.root_widget) {
                (Some(window), Some(root)) if find_workspace(root.as_ref(), target).is_some() => {
                    Some(window.id())
                }
                _ => self
                    .secondary_windows
                    .values()
                    .find(|window| find_workspace(window.root_widget.as_ref(), target).is_some())
                    .map(|window| window.id),
            };
            let result = if destination == Some(source) {
                self.root_of_mut(source)
                    .map_or(Err("Window missing".to_string()), |root| {
                        apply_dock_move(root, None, &request).map_err(|e| e.to_string())
                    })
            } else {
                // Take the source's tree out for the move, so both trees can
                // be borrowed; it goes back whatever the result.
                let is_main = self.window.as_ref().is_some_and(|w| w.id() == source);
                let taken = if is_main {
                    self.root_widget.take()
                } else {
                    self.secondary_windows.get_mut(&source).map(|window| {
                        std::mem::replace(
                            &mut window.root_widget,
                            Box::new(iron_engine_core::core::widget::FlexContainer::col()),
                        )
                    })
                };
                let result = match (taken, destination) {
                    (Some(mut source_root), Some(destination)) => {
                        let result = self.root_of_mut(destination).map_or(
                            Err("Window missing".to_string()),
                            |root| {
                                apply_dock_move(source_root.as_mut(), Some(root), &request)
                                    .map_err(|e| e.to_string())
                            },
                        );
                        (Some(source_root), result)
                    }
                    (taken, _) => (taken, Err("Workspace missing".to_string())),
                };
                match result {
                    (Some(root), result) => {
                        if is_main {
                            self.root_widget = Some(root);
                        } else if let Some(window) = self.secondary_windows.get_mut(&source) {
                            window.root_widget = root;
                        }
                        result
                    }
                    (None, result) => result,
                }
            };
            if let Err(error) = result {
                log_warn!("[iron-engine-ui] Docking cancelled: {error}");
            }
        }
        self.redraw_invalidated = true;
        if let Some(window) = &self.window {
            request_redraw(window, &self.diagnostics);
        }
        for window in self.secondary_windows.values() {
            request_redraw(&window.window, &self.diagnostics);
        }
    }

    /// The tree of window `id`.
    fn root_of_mut(&mut self, id: WindowId) -> Option<&mut (dyn Widget + 'static)> {
        if let Some(window) = self.secondary_windows.get_mut(&id) {
            return Some(window.root_widget.as_mut());
        }
        match (&self.window, &mut self.root_widget) {
            (Some(window), Some(root)) if window.id() == id => Some(root.as_mut()),
            _ => None,
        }
    }
}
