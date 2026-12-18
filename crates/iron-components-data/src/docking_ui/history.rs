//! Decision 3: undo/redo of the docking layout in [`DockWorkspaceView`].
//!
//! [`DockHistoryController`] is the UI-thread handle a toolbar uses: it queues
//! undo/redo for the workspace it is attached to and exposes `Signal`s for
//! "can undo", "can redo" and the last [`LayoutChangeReason`]. The workspace
//! keeps an [`iron_engine_core::docking::DockHistory`]: commands it applies (dock, float,
//! close) are recorded with their reason, and direct manipulation (split and
//! window drags, projected on pointer release) becomes one step per gesture
//! (`end_gesture` on release). Ctrl+Z / Ctrl+Shift+Z (Cmd on macOS) reach the
//! workspace when the focused widget (e.g. a text editor) ignores them.
//!
//! [`DockWorkspaceView`]: super::DockWorkspaceView

use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::docking::LayoutChangeReason;
use iron_engine_core::locale::{Locale, UiStrings};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Queued history request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoryRequest {
    Undo,
    Redo,
}

type Wakeup = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub(crate) struct ControllerState {
    pub(crate) owner: Option<WidgetId>,
    pub(crate) request: Option<HistoryRequest>,
    pub(crate) wakeup: Option<Wakeup>,
    /// Marks of the bound workspace; a queued request marks its
    /// tick, so a workspace at rest is visited and serves it.
    pub(crate) marks: Option<iron_engine_core::core::dirty::DirtyFlags>,
}

/// Why a layout history could not be attached to a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DockHistoryError {
    /// The workspace already has a layout history.
    AlreadyAttached,
    /// The controller is bound to another workspace.
    ControllerInUse,
}

impl DockHistoryError {
    /// Message in the requested language (`dock_history_*` keys of
    /// `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::AlreadyAttached => strings.dock_history_already_attached,
            Self::ControllerInUse => strings.dock_history_controller_in_use,
        }
        .to_string()
    }
}

impl std::fmt::Display for DockHistoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for DockHistoryError {}

/// UI-thread handle to the layout history of one workspace
/// ([`DockWorkspaceView::attach_history`](super::DockWorkspaceView::attach_history)).
#[derive(Clone)]
pub struct DockHistoryController {
    pub(crate) state: Rc<RefCell<ControllerState>>,
    can_undo: Signal<bool>,
    can_redo: Signal<bool>,
    last_change: Signal<Option<LayoutChangeReason>>,
}

impl std::fmt::Debug for DockHistoryController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockHistoryController")
            .field("owner", &self.state.borrow().owner)
            .finish_non_exhaustive()
    }
}

impl Default for DockHistoryController {
    fn default() -> Self {
        Self::new()
    }
}

impl DockHistoryController {
    /// Creates a detached controller (attach it to a workspace to use it).
    pub fn new() -> Self {
        Self {
            state: Rc::default(),
            can_undo: Signal::new(false),
            can_redo: Signal::new(false),
            last_change: Signal::new(None),
        }
    }

    /// `true` while there is a layout step to undo.
    pub fn can_undo(&self) -> Signal<bool> {
        self.can_undo
    }

    /// `true` while there is a layout step to redo.
    pub fn can_redo(&self) -> Signal<bool> {
        self.can_redo
    }

    /// Reason of the last layout change (`Undo(..)`/`Redo(..)` after those).
    pub fn last_change(&self) -> Signal<Option<LayoutChangeReason>> {
        self.last_change
    }

    /// Queues an undo; `false` when detached or there is nothing to undo.
    pub fn undo(&self) -> bool {
        self.request(HistoryRequest::Undo, self.can_undo)
    }

    /// Queues a redo; `false` when detached or there is nothing to redo.
    pub fn redo(&self) -> bool {
        self.request(HistoryRequest::Redo, self.can_redo)
    }

    fn request(&self, request: HistoryRequest, allowed: Signal<bool>) -> bool {
        if self.state.borrow().owner.is_none() || !allowed.get_untracked_or(false) {
            return false;
        }
        let wakeup = {
            let mut state = self.state.borrow_mut();
            state.request = Some(request);
            if let Some(marks) = &state.marks {
                marks.mark(iron_engine_core::core::dirty::Dirty::TICK);
            }
            state.wakeup.clone()
        };
        if let Some(wakeup) = wakeup {
            wakeup();
        }
        true
    }

    /// Publishes the history state (called by the workspace).
    pub(crate) fn publish(
        &self,
        can_undo: bool,
        can_redo: bool,
        reason: Option<&LayoutChangeReason>,
    ) {
        if self.can_undo.get_untracked_or(!can_undo) != can_undo {
            self.can_undo.set(can_undo);
        }
        if self.can_redo.get_untracked_or(!can_redo) != can_redo {
            self.can_redo.set(can_redo);
        }
        if let Some(reason) = reason {
            self.last_change.set(Some(reason.clone()));
        }
    }
}

/// Untracked read with a fallback for a disposed signal.
trait UntrackedOr<T> {
    fn get_untracked_or(&self, fallback: T) -> T;
}

impl<T: Clone + 'static> UntrackedOr<T> for Signal<T> {
    fn get_untracked_or(&self, fallback: T) -> T {
        self.try_get_untracked().unwrap_or(fallback)
    }
}

#[cfg(test)]
mod dock_history_error_tests {
    use super::DockHistoryError;

    #[test]
    fn dock_history_error_keeps_its_wording() {
        assert_eq!(
            DockHistoryError::AlreadyAttached.to_string(),
            "Workspace already has a layout history"
        );
        assert_eq!(
            DockHistoryError::ControllerInUse.to_string(),
            "History controller already bound to another workspace"
        );
    }
}
