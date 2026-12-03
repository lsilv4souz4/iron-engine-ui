//! Undo/redo of layout changes and a change observer that reports the reason.
//!
//! [`DockHistory`] wraps a [`WorkspaceModel`] and routes every command through
//! it. Before each layout change it keeps a copy of the model (a snapshot,
//! like FlexLayout's `useUndo`) in a buffer of configurable size
//! ([`DEFAULT_HISTORY_LIMIT`] by default). Switching the active tab
//! (`SelectTab`) is not recorded, as in FlexLayout: it is not a layout change.
//!
//! Code outside the UI (persistence, agents, platform) installs an observer
//! with [`DockHistory::set_observer`] and receives a [`LayoutChange`] with the
//! reason ([`LayoutChangeReason`], which carries the whole command, including
//! the identity of the panel, group, split or window). Without an observer the
//! cost is zero. State read by widgets stays a `Signal` in `iron-engine-core`.

use std::collections::VecDeque;

use crate::docking::commands::{DockCommand, InvariantError};
use crate::docking::model::{DockNode, NodeIndex, PanelId, WorkspaceModel};

/// Default number of undo steps kept (same as FlexLayout).
pub const DEFAULT_HISTORY_LIMIT: usize = 100;

/// What caused a layout change.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutChangeReason {
    /// An atomic command ([`WorkspaceModel::apply`]).
    Command(DockCommand),
    /// A batch transaction ([`WorkspaceModel::apply_batch`]).
    Batch(Vec<DockCommand>),
    /// Split resized honoring minimum sizes
    /// ([`WorkspaceModel::resize_split_within`]); `ratio` is the applied ratio.
    ResizeSplitWithin {
        /// Resized split.
        split_id: NodeIndex,
        /// Ratio applied after clamping.
        ratio: f32,
    },
    /// Floating window moved ([`WorkspaceModel::move_floating`]).
    MoveFloating {
        /// Moved window.
        window: NodeIndex,
    },
    /// Floating window resized ([`WorkspaceModel::resize_floating`]).
    ResizeFloating {
        /// Resized window.
        window: NodeIndex,
    },
    /// Floating window closed ([`WorkspaceModel::close_floating`]).
    CloseFloating {
        /// Closed window.
        window: NodeIndex,
        /// Panels it contained.
        panels: Vec<PanelId>,
    },
    /// Whole layout replaced ([`DockHistory::replace`], e.g. when loading a
    /// saved snapshot).
    Replace,
    /// Undo: the reason of the step that was undone.
    Undo(Box<LayoutChangeReason>),
    /// Redo: the reason of the step that was redone.
    Redo(Box<LayoutChangeReason>),
}

/// Notification delivered to the observer after each applied change.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutChange {
    /// What caused the change.
    pub reason: LayoutChangeReason,
    /// Whether the change was recorded in the undo history.
    pub recorded: bool,
    /// Whether there is a step to undo after the change.
    pub can_undo: bool,
    /// Whether there is a step to redo after the change.
    pub can_redo: bool,
}

type Observer = Box<dyn FnMut(&LayoutChange, &WorkspaceModel)>;

#[derive(Debug, Clone)]
struct Entry {
    before: WorkspaceModel,
    reason: LayoutChangeReason,
}

/// Workspace with undo/redo history and a change observer.
pub struct DockHistory {
    model: WorkspaceModel,
    undo: VecDeque<Entry>,
    redo: Vec<(WorkspaceModel, LayoutChangeReason)>,
    limit: usize,
    coalesce: bool,
    observer: Option<Observer>,
}

impl std::fmt::Debug for DockHistory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockHistory")
            .field("model", &self.model)
            .field("undo_len", &self.undo.len())
            .field("redo_len", &self.redo.len())
            .field("limit", &self.limit)
            .field("has_observer", &self.observer.is_some())
            .finish()
    }
}

impl DockHistory {
    /// Wraps `model` with the default limit ([`DEFAULT_HISTORY_LIMIT`]).
    pub fn new(model: WorkspaceModel) -> Self {
        Self::with_limit(model, DEFAULT_HISTORY_LIMIT)
    }

    /// Wraps `model` keeping at most `limit` steps (0 disables history).
    pub fn with_limit(model: WorkspaceModel, limit: usize) -> Self {
        Self {
            model,
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit,
            coalesce: false,
            observer: None,
        }
    }

    /// Current model (read-only; change it through this type's methods).
    pub fn model(&self) -> &WorkspaceModel {
        &self.model
    }

    /// Returns the model, discarding the history.
    pub fn into_model(self) -> WorkspaceModel {
        self.model
    }

    /// Current step limit.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Changes the limit; drops the oldest steps that no longer fit.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        while self.undo.len() > limit {
            self.undo.pop_front();
        }
        self.redo.truncate(limit);
    }

    /// Installs the observer called after each applied change (replaces the previous one).
    pub fn set_observer(&mut self, observer: impl FnMut(&LayoutChange, &WorkspaceModel) + 'static) {
        self.observer = Some(Box::new(observer));
    }

    /// Removes the observer.
    pub fn clear_observer(&mut self) {
        self.observer = None;
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Number of steps available to undo.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Number of steps available to redo.
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Forgets all history (the model stays as is).
    pub fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.coalesce = false;
    }

    /// Ends a continuous gesture (releasing the split or the window): the next
    /// resize/move opens a new undo step. While the gesture lasts, consecutive
    /// steps on the same split or window merge into one.
    pub fn end_gesture(&mut self) {
        self.coalesce = false;
    }

    /// Applies a command ([`WorkspaceModel::apply`]).
    pub fn apply(&mut self, cmd: DockCommand) -> Result<(), InvariantError> {
        let record = !matches!(cmd, DockCommand::SelectTab { .. });
        let before = record.then(|| self.model.clone());
        self.model.apply(cmd.clone())?;
        self.commit(before, LayoutChangeReason::Command(cmd));
        Ok(())
    }

    /// Applies an atomic batch ([`WorkspaceModel::apply_batch`]); a single undo step.
    pub fn apply_batch(&mut self, commands: &[DockCommand]) -> Result<(), InvariantError> {
        let before = self.model.clone();
        self.model.apply_batch(commands)?;
        self.commit(Some(before), LayoutChangeReason::Batch(commands.to_vec()));
        Ok(())
    }

    /// [`WorkspaceModel::resize_split_within`] with history.
    pub fn resize_split_within(
        &mut self,
        split_id: NodeIndex,
        new_ratio: f32,
        extent: f32,
    ) -> Result<f32, InvariantError> {
        let before = self.model.clone();
        let ratio = self
            .model
            .resize_split_within(split_id, new_ratio, extent)?;
        self.commit(
            Some(before),
            LayoutChangeReason::ResizeSplitWithin { split_id, ratio },
        );
        Ok(ratio)
    }

    /// [`WorkspaceModel::move_floating`] with history.
    pub fn move_floating(
        &mut self,
        window: NodeIndex,
        x: f32,
        y: f32,
    ) -> Result<(), InvariantError> {
        let before = self.model.clone();
        self.model.move_floating(window, x, y)?;
        self.commit(Some(before), LayoutChangeReason::MoveFloating { window });
        Ok(())
    }

    /// [`WorkspaceModel::resize_floating`] with history.
    pub fn resize_floating(
        &mut self,
        window: NodeIndex,
        width: f32,
        height: f32,
    ) -> Result<(f32, f32), InvariantError> {
        let before = self.model.clone();
        let size = self.model.resize_floating(window, width, height)?;
        self.commit(Some(before), LayoutChangeReason::ResizeFloating { window });
        Ok(size)
    }

    /// [`WorkspaceModel::close_floating`] with history.
    pub fn close_floating(&mut self, window: NodeIndex) -> Result<Vec<PanelId>, InvariantError> {
        let before = self.model.clone();
        let panels = self.model.close_floating(window)?;
        self.commit(
            Some(before),
            LayoutChangeReason::CloseFloating {
                window,
                panels: panels.clone(),
            },
        );
        Ok(panels)
    }

    /// Replaces the whole layout (e.g. when loading a snapshot); undoable.
    pub fn replace(&mut self, model: WorkspaceModel) {
        let before = std::mem::replace(&mut self.model, model);
        self.commit(Some(before), LayoutChangeReason::Replace);
    }

    /// Takes a model that a UI already changed by direct manipulation (the
    /// docking widgets project their state onto the model when the pointer is
    /// released) and records it as one undo step.
    ///
    /// `reason` is the command the UI applied, when it knows it; with `None`
    /// the reason is inferred: one split ratio changed gives
    /// [`LayoutChangeReason::ResizeSplitWithin`], one floating window moved or
    /// resized gives [`LayoutChangeReason::MoveFloating`] /
    /// [`LayoutChangeReason::ResizeFloating`], anything else
    /// [`LayoutChangeReason::Replace`]. A model that only differs in the
    /// selection (active tab, focused panel, window stacking) is adopted
    /// without a step, like `SelectTab`. An identical model does nothing.
    pub fn adopt(&mut self, model: WorkspaceModel, reason: Option<LayoutChangeReason>) {
        if model == self.model {
            return;
        }
        let layout_changed = selection_free(&self.model) != selection_free(&model);
        let reason = reason.unwrap_or_else(|| infer_reason(&self.model, &model));
        let before = std::mem::replace(&mut self.model, model);
        self.commit(layout_changed.then_some(before), reason);
    }

    /// Undoes the last step. Returns `false` if there was nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo.pop_back() else {
            return false;
        };
        let after = std::mem::replace(&mut self.model, entry.before);
        self.redo.push((after, entry.reason.clone()));
        self.coalesce = false;
        self.notify(LayoutChangeReason::Undo(Box::new(entry.reason)), false);
        true
    }

    /// Redoes the last undone step. Returns `false` if there was nothing to redo.
    pub fn redo(&mut self) -> bool {
        let Some((after, reason)) = self.redo.pop() else {
            return false;
        };
        let before = std::mem::replace(&mut self.model, after);
        self.push_undo(Entry {
            before,
            reason: reason.clone(),
        });
        self.coalesce = false;
        self.notify(LayoutChangeReason::Redo(Box::new(reason)), false);
        true
    }

    fn commit(&mut self, before: Option<WorkspaceModel>, reason: LayoutChangeReason) {
        let mut recorded = false;
        if let Some(before) = before {
            // A command that changed nothing (e.g. split left in place) does
            // not become an empty undo step.
            if before != self.model && self.limit > 0 {
                recorded = true;
                self.redo.clear();
                let merge = self.coalesce
                    && self
                        .undo
                        .back()
                        .is_some_and(|last| same_gesture(&last.reason, &reason));
                if merge {
                    if let Some(last) = self.undo.back_mut() {
                        last.reason = reason.clone();
                    }
                } else {
                    self.push_undo(Entry {
                        before,
                        reason: reason.clone(),
                    });
                }
                self.coalesce = gesture_key(&reason).is_some();
            }
        }
        self.notify(reason, recorded);
    }

    fn push_undo(&mut self, entry: Entry) {
        if self.limit == 0 {
            return;
        }
        if self.undo.len() >= self.limit {
            self.undo.pop_front();
        }
        self.undo.push_back(entry);
    }

    fn notify(&mut self, reason: LayoutChangeReason, recorded: bool) {
        if self.observer.is_none() {
            return;
        }
        let change = LayoutChange {
            reason,
            recorded,
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
        };
        if let Some(observer) = self.observer.as_mut() {
            observer(&change, &self.model);
        }
    }
}

/// Copy of `model` without the selection state (active tab, focused panel,
/// window stacking), to tell layout changes from selection changes.
fn selection_free(model: &WorkspaceModel) -> WorkspaceModel {
    fn clear(node: &mut DockNode) {
        match node {
            DockNode::Split { first, second, .. } => {
                clear(first);
                clear(second);
            }
            DockNode::Tabs(group) => group.active_tab = 0,
        }
    }
    let mut model = model.clone();
    model.focused_panel = None;
    if let Some(root) = model.root.as_mut() {
        clear(root);
    }
    for window in &mut model.floating {
        window.z_order = 0;
        clear(&mut window.root);
    }
    model.floating.sort_by_key(|w| w.id);
    model
}

fn split_ratios(node: Option<&DockNode>, out: &mut Vec<(NodeIndex, f32)>) {
    if let Some(DockNode::Split {
        id,
        ratio,
        first,
        second,
        ..
    }) = node
    {
        out.push((*id, *ratio));
        split_ratios(Some(first), out);
        split_ratios(Some(second), out);
    }
}

/// Reason of a change made outside the commands (see [`DockHistory::adopt`]).
fn infer_reason(before: &WorkspaceModel, after: &WorkspaceModel) -> LayoutChangeReason {
    let (a, b) = (selection_free(before), selection_free(after));
    // One split ratio changed and nothing else.
    let (mut ra, mut rb) = (Vec::new(), Vec::new());
    split_ratios(a.root.as_ref(), &mut ra);
    split_ratios(b.root.as_ref(), &mut rb);
    let changed: Vec<_> = ra
        .iter()
        .zip(&rb)
        .filter(|(x, y)| x.0 == y.0 && x.1 != y.1)
        .collect();
    if let ([(_, (split_id, ratio))], true) = (changed.as_slice(), ra.len() == rb.len()) {
        let mut probe = a.clone();
        let resized = probe.apply(DockCommand::ResizeSplit {
            split_id: *split_id,
            new_ratio: *ratio,
        });
        if resized.is_ok() && probe == b {
            return LayoutChangeReason::ResizeSplitWithin {
                split_id: *split_id,
                ratio: *ratio,
            };
        }
    }
    // One floating window moved or resized and nothing else.
    if a.root == b.root && a.floating.len() == b.floating.len() {
        let moved: Vec<_> = a
            .floating
            .iter()
            .zip(&b.floating)
            .filter(|(x, y)| x != y)
            .collect();
        if let [(x, y)] = moved.as_slice() {
            let mut same = (*y).clone();
            same.bounds = x.bounds;
            if x.id == y.id && **x == same {
                let resized =
                    x.bounds.width != y.bounds.width || x.bounds.height != y.bounds.height;
                return if resized {
                    LayoutChangeReason::ResizeFloating { window: x.id }
                } else {
                    LayoutChangeReason::MoveFloating { window: x.id }
                };
            }
        }
    }
    LayoutChangeReason::Replace
}

/// Continuous-gesture key: (kind, target).
fn gesture_key(reason: &LayoutChangeReason) -> Option<(u8, NodeIndex)> {
    match reason {
        LayoutChangeReason::Command(DockCommand::ResizeSplit { split_id, .. })
        | LayoutChangeReason::ResizeSplitWithin { split_id, .. } => Some((0, *split_id)),
        LayoutChangeReason::MoveFloating { window } => Some((1, *window)),
        LayoutChangeReason::ResizeFloating { window } => Some((2, *window)),
        _ => None,
    }
}

fn same_gesture(a: &LayoutChangeReason, b: &LayoutChangeReason) -> bool {
    match (gesture_key(a), gesture_key(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

#[cfg(test)]
#[allow(
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::docking::model::DockZone;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn p(s: &str) -> PanelId {
        PanelId(s.to_string())
    }

    fn workspace() -> WorkspaceModel {
        let mut ws = WorkspaceModel::new();
        for panel in ["a", "b", "c"] {
            let target_group = ws.find_panel_group(&p("a")).map(|g| g.id);
            ws.apply(DockCommand::DockPanel {
                source_panel: p(panel),
                target_group,
                zone: DockZone::CenterTab,
            })
            .unwrap();
        }
        ws
    }

    fn dock_right(panel: &str) -> DockCommand {
        let group = workspace().find_panel_group(&p("a")).unwrap().id;
        DockCommand::DockPanel {
            source_panel: p(panel),
            target_group: Some(group),
            zone: DockZone::Right,
        }
    }

    fn first_split(ws: &WorkspaceModel) -> NodeIndex {
        match &ws.root {
            Some(crate::docking::model::DockNode::Split { id, .. }) => *id,
            _ => panic!("no split"),
        }
    }

    #[test]
    fn undo_redo_restore_layout() {
        let original = workspace();
        let mut h = DockHistory::new(original.clone());
        h.apply(dock_right("b")).unwrap();
        let docked = h.model().clone();
        assert_ne!(docked, original);
        assert!(h.undo());
        assert_eq!(h.model(), &original);
        assert!(h.redo());
        assert_eq!(h.model(), &docked);
        assert!(!h.redo());
    }

    #[test]
    fn select_tab_is_not_recorded() {
        let mut h = DockHistory::new(workspace());
        h.apply(DockCommand::SelectTab { panel: p("b") }).unwrap();
        assert!(!h.can_undo());
    }

    #[test]
    fn new_change_clears_redo() {
        let mut h = DockHistory::new(workspace());
        h.apply(dock_right("b")).unwrap();
        h.undo();
        assert!(h.can_redo());
        h.apply(DockCommand::ClosePanel { panel: p("c") }).unwrap();
        assert!(!h.can_redo());
    }

    #[test]
    fn limit_drops_oldest() {
        let mut h = DockHistory::with_limit(workspace(), 2);
        for panel in ["a", "b", "c"] {
            h.apply(DockCommand::ClosePanel { panel: p(panel) })
                .unwrap_or(());
        }
        assert_eq!(h.undo_len(), 2);
        h.set_limit(1);
        assert_eq!(h.undo_len(), 1);
        let mut off = DockHistory::with_limit(workspace(), 0);
        off.apply(dock_right("b")).unwrap();
        assert!(!off.can_undo());
    }

    #[test]
    fn failed_command_records_nothing_and_does_not_notify() {
        let calls = Rc::new(RefCell::new(0));
        let mut h = DockHistory::new(workspace());
        let c = calls.clone();
        h.set_observer(move |_, _| *c.borrow_mut() += 1);
        assert!(h.apply(DockCommand::ClosePanel { panel: p("zz") }).is_err());
        assert!(!h.can_undo());
        assert_eq!(*calls.borrow(), 0);
    }

    #[test]
    fn observer_receives_reason_with_identity() {
        let log: Rc<RefCell<Vec<LayoutChange>>> = Rc::default();
        let mut h = DockHistory::new(workspace());
        let l = log.clone();
        h.set_observer(move |change, _| l.borrow_mut().push(change.clone()));
        h.apply(DockCommand::ClosePanel { panel: p("c") }).unwrap();
        h.apply(DockCommand::SelectTab { panel: p("b") }).unwrap();
        h.undo();
        let log = log.borrow();
        assert_eq!(
            log[0].reason,
            LayoutChangeReason::Command(DockCommand::ClosePanel { panel: p("c") })
        );
        assert!(log[0].recorded && log[0].can_undo);
        assert!(!log[1].recorded);
        assert_eq!(
            log[2].reason,
            LayoutChangeReason::Undo(Box::new(LayoutChangeReason::Command(
                DockCommand::ClosePanel { panel: p("c") }
            )))
        );
        assert!(log[2].can_redo);
    }

    #[test]
    fn resize_drag_coalesces_until_end_gesture() {
        let mut h = DockHistory::new(workspace());
        h.apply(dock_right("b")).unwrap();
        let split = first_split(h.model());
        let docked = h.model().clone();
        for r in [0.3, 0.35, 0.4] {
            h.apply(DockCommand::ResizeSplit {
                split_id: split,
                new_ratio: r,
            })
            .unwrap();
        }
        assert_eq!(h.undo_len(), 2);
        h.end_gesture();
        h.apply(DockCommand::ResizeSplit {
            split_id: split,
            new_ratio: 0.6,
        })
        .unwrap();
        assert_eq!(h.undo_len(), 3);
        h.undo();
        h.undo();
        assert_eq!(h.model(), &docked);
    }

    #[test]
    fn replace_is_undoable() {
        let original = workspace();
        let mut h = DockHistory::new(original.clone());
        h.replace(WorkspaceModel::new());
        assert!(h.undo());
        assert_eq!(h.model(), &original);
    }

    #[test]
    fn adopt_infers_split_resize_and_skips_selection() {
        let mut ws = workspace();
        ws.apply(dock_right("c")).unwrap();
        let split = first_split(&ws);
        let mut h = DockHistory::new(ws.clone());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        h.set_observer(move |change, _| log.borrow_mut().push(change.clone()));

        // Selection only: adopted, no step.
        let mut selected = ws.clone();
        selected
            .apply(DockCommand::SelectTab { panel: p("a") })
            .unwrap();
        selected.focused_panel = Some(p("a"));
        h.adopt(selected.clone(), None);
        assert_eq!(h.model(), &selected);
        assert!(!h.can_undo());

        // A split dragged by the UI: one step with the inferred reason.
        let mut dragged = selected.clone();
        dragged
            .apply(DockCommand::ResizeSplit {
                split_id: split,
                new_ratio: 0.3,
            })
            .unwrap();
        h.adopt(dragged.clone(), None);
        assert!(h.can_undo());
        let last = seen.borrow().last().cloned().unwrap();
        assert!(last.recorded);
        assert!(matches!(
            last.reason,
            LayoutChangeReason::ResizeSplitWithin { split_id, .. } if split_id == split
        ));
        // Same model again: nothing happens.
        h.adopt(dragged, None);
        assert_eq!(h.undo_len(), 1);
        assert!(h.undo());
        assert_eq!(h.model(), &selected);
    }

    #[test]
    fn adopt_keeps_the_given_reason_and_falls_back_to_replace() {
        let ws = workspace();
        let mut h = DockHistory::new(ws.clone());
        let mut docked = ws.clone();
        docked.apply(dock_right("b")).unwrap();
        h.adopt(
            docked.clone(),
            Some(LayoutChangeReason::Command(dock_right("b"))),
        );
        let mut closed = docked.clone();
        closed
            .apply(DockCommand::ClosePanel { panel: p("c") })
            .unwrap();
        let seen = Rc::new(RefCell::new(None));
        let log = seen.clone();
        h.set_observer(move |change, _| *log.borrow_mut() = Some(change.reason.clone()));
        h.adopt(closed, None);
        assert_eq!(*seen.borrow(), Some(LayoutChangeReason::Replace));
        assert_eq!(h.undo_len(), 2);
        h.undo();
        assert_eq!(
            *seen.borrow(),
            Some(LayoutChangeReason::Undo(Box::new(
                LayoutChangeReason::Replace
            )))
        );
        h.undo();
        assert_eq!(h.model(), &ws);
    }
}
