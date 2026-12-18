//! Decision 3: layout history of the workspace (see `docking::history`).

use super::*;
use crate::docking_ui::history::{DockHistoryController, DockHistoryError, HistoryRequest};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::docking::{DockHistory, LayoutChangeReason};

/// History owned by the workspace while a controller is attached.
pub(crate) struct ViewHistory {
    pub(super) history: DockHistory,
    pub(super) controller: DockHistoryController,
    /// Reason of the command the workspace just applied, for the next record.
    pub(super) pending_reason: Option<LayoutChangeReason>,
}

impl std::fmt::Debug for ViewHistory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewHistory")
            .field("history", &self.history)
            .finish_non_exhaustive()
    }
}

impl Drop for ViewHistory {
    fn drop(&mut self) {
        let mut state = self.controller.state.borrow_mut();
        state.owner = None;
        state.request = None;
        state.wakeup = None;
        state.marks = None;
        drop(state);
        self.controller.publish(false, false, None);
    }
}

impl DockWorkspaceView {
    /// Turns on undo/redo of the layout, driven by `controller` (buttons) and
    /// by Ctrl+Z / Ctrl+Shift+Z (Cmd on macOS) when the focused widget
    /// ignores them. The current layout is the starting point.
    pub fn attach_history(
        &mut self,
        controller: DockHistoryController,
    ) -> Result<(), DockHistoryError> {
        if self.history.is_some() {
            return Err(DockHistoryError::AlreadyAttached);
        }
        if controller.state.borrow().owner.is_some() {
            return Err(DockHistoryError::ControllerInUse);
        }
        self.sync_state_to_model();
        {
            let mut state = controller.state.borrow_mut();
            state.owner = Some(self.id);
            // A request queued by the app marks the workspace's tick.
            state.marks = Some(self.retained.handle());
        }
        let mut history = DockHistory::new(self.model.clone());
        let publisher = controller.clone();
        history.set_observer(move |change, _| {
            publisher.publish(change.can_undo, change.can_redo, Some(&change.reason));
        });
        controller.publish(false, false, None);
        self.history = Some(ViewHistory {
            history,
            controller,
            pending_reason: None,
        });
        Ok(())
    }

    /// Builder form of [`attach_history`](Self::attach_history).
    pub fn with_history(
        mut self,
        controller: DockHistoryController,
    ) -> Result<Self, DockHistoryError> {
        self.attach_history(controller)?;
        Ok(self)
    }

    /// The layout history, when attached.
    pub fn history(&self) -> Option<&DockHistory> {
        self.history.as_ref().map(|h| &h.history)
    }

    /// Undoes the last layout step. `false` when there is nothing to undo,
    /// no history, or a drag is in progress.
    pub fn undo_layout(&mut self) -> bool {
        self.step_history(HistoryRequest::Undo)
    }

    /// Redoes the last undone layout step (same conditions as `undo_layout`).
    pub fn redo_layout(&mut self) -> bool {
        self.step_history(HistoryRequest::Redo)
    }

    fn step_history(&mut self, request: HistoryRequest) -> bool {
        if self.tab_drag.is_some() || self.pending_undock_to_native.is_some() {
            return false;
        }
        // A change not recorded yet (e.g. a split released elsewhere) is
        // recorded first, so undo goes back from what is on screen.
        self.sync_state_to_model();
        self.record_history(true);
        let Some(view) = self.history.as_mut() else {
            return false;
        };
        let stepped = match request {
            HistoryRequest::Undo => view.history.undo(),
            HistoryRequest::Redo => view.history.redo(),
        };
        if !stepped {
            return false;
        }
        let model = view.history.model().clone();
        self.show_history_model(model);
        true
    }

    /// Puts a model from the history on screen, keeping the live panel widgets
    /// (a closed panel's widget stays in the registry, so undoing a close
    /// brings back the same widget).
    fn show_history_model(&mut self, model: WorkspaceModel) {
        self.harvest_live_widgets();
        self.model = model;
        self.rebuild_widget_tree();
        if let Some(shared) = &self.shared_model {
            if let Ok(mut lock) = shared.lock() {
                *lock = self.model.clone();
            }
        }
    }

    /// Records the current model in the history if it changed; `gesture_end`
    /// closes a continuous drag (pointer released).
    pub(super) fn record_history(&mut self, gesture_end: bool) {
        let Some(view) = self.history.as_mut() else {
            return;
        };
        let reason = view.pending_reason.take();
        if view.history.model() != &self.model {
            view.history.adopt(self.model.clone(), reason);
        }
        if gesture_end {
            view.history.end_gesture();
        }
    }

    /// Applies a command to the model and, when it worked, remembers it as
    /// the reason of the next history step.
    pub(super) fn apply_noted(&mut self, command: DockCommand) -> bool {
        let reason = self
            .history
            .is_some()
            .then(|| LayoutChangeReason::Command(command.clone()));
        let applied = self.model.apply(command).is_ok();
        if let (true, Some(view)) = (applied, self.history.as_mut()) {
            view.pending_reason = reason;
        }
        applied
    }

    /// Runs a queued controller request (from `tick`).
    pub(super) fn tick_history(&mut self) -> bool {
        // Changes that reached the model outside events (persistence restore).
        self.record_history(false);
        let request = self
            .history
            .as_ref()
            .and_then(|view| view.controller.state.borrow_mut().request.take());
        match request {
            Some(request) => {
                self.step_history(request);
                true
            }
            None => false,
        }
    }

    pub(super) fn set_history_wakeup(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some(view) = &self.history {
            view.controller.state.borrow_mut().wakeup = Some(wakeup);
        }
    }

    /// Ctrl+Z / Ctrl+Shift+Z. `None` when it is not one of them or there is
    /// no history (the key keeps bubbling).
    pub(super) fn history_shortcut(&mut self, event: &DomEvent) -> Option<EventResponse> {
        let DomEventKind::KeyDown {
            ctrl: true,
            alt: false,
            shift,
            key_code: vk::Z,
        } = event.kind
        else {
            return None;
        };
        self.history.as_ref()?;
        if shift {
            self.redo_layout();
        } else {
            self.undo_layout();
        }
        Some(EventResponse::Consumed)
    }
}
