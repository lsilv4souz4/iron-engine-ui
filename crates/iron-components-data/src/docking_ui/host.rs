//! Docking as a capability of the components layer.
//!
//! The base [`Widget`] trait knows nothing about docking: it only exposes generic
//! introspection (`as_any`, [`Widget::visit_children`] and
//! [`Widget::visit_children_mut`]). This module walks the tree with that
//! visitor and finds the docking points ([`DockingHost`]) by downcast.
//!
//! Cost: each function below is a depth-first walk that stops at the
//! first result — the same order of magnitude as the trait's old
//! recursive methods (which also walked the tree on every call). The
//! per-node type test is a `TypeId` comparison.
use super::{
    DockLanding, DockWorkspaceView, NativeDockTarget, NativePanelFrame, NativePanelTransfer,
};
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::docking::PanelId;

/// Native undocking request: panel, title, position and live widget.
pub type PendingNativeUndock = (PanelId, String, LogicalPoint, Option<Box<dyn Widget>>);

/// Widget that is a docking point: a [`DockWorkspaceView`] or the frame
/// ([`NativePanelFrame`]) of a panel undocked into a native window.
///
/// Find it in a tree with [`find_docking_host`] /
/// [`find_docking_host_mut`]; transparent wrappers (`StateObserver`,
/// `Md3Modal`, `Md3Transform`) are traversed by the child visitor.
pub trait DockingHost {
    /// The workspace of this docking point, if it is one.
    fn workspace(&self) -> Option<&DockWorkspaceView> {
        None
    }
    /// Mutable version of [`DockingHost::workspace`].
    fn workspace_mut(&mut self) -> Option<&mut DockWorkspaceView> {
        None
    }
    /// Takes the live content out of a native panel frame.
    fn take_native_panel_content(&mut self) -> Option<Box<dyn Widget>> {
        None
    }
    /// Returns the content to a native panel frame; on failure returns the widget.
    fn replace_native_panel_content(
        &mut self,
        widget: Box<dyn Widget>,
    ) -> Result<(), Box<dyn Widget>> {
        Err(widget)
    }
}

/// The widget itself as a [`DockingHost`], without walking children.
pub fn as_docking_host<'a>(widget: &'a (dyn Widget + '_)) -> Option<&'a dyn DockingHost> {
    let any = widget.as_any();
    if let Some(workspace) = any.downcast_ref::<DockWorkspaceView>() {
        return Some(workspace);
    }
    any.downcast_ref::<NativePanelFrame>()
        .map(|frame| frame as &dyn DockingHost)
}

/// Mutable version of [`as_docking_host`].
pub fn as_docking_host_mut<'a>(
    widget: &'a mut (dyn Widget + '_),
) -> Option<&'a mut dyn DockingHost> {
    let any = widget.as_any_mut();
    if any.is::<DockWorkspaceView>() {
        return any
            .downcast_mut::<DockWorkspaceView>()
            .map(|workspace| workspace as &mut dyn DockingHost);
    }
    any.downcast_mut::<NativePanelFrame>()
        .map(|frame| frame as &mut dyn DockingHost)
}

fn as_workspace<'a>(widget: &'a (dyn Widget + '_)) -> Option<&'a DockWorkspaceView> {
    widget.as_any().downcast_ref::<DockWorkspaceView>()
}

/// First docking point in pre-order (including `root` itself).
pub fn find_docking_host<'a>(root: &'a (dyn Widget + '_)) -> Option<&'a dyn DockingHost> {
    if let Some(host) = as_docking_host(root) {
        return Some(host);
    }
    let mut found = None;
    root.visit_children(&mut |child| {
        if found.is_none() {
            found = find_docking_host(child);
        }
    });
    found
}

/// Mutable version of [`find_docking_host`].
pub fn find_docking_host_mut<'a>(
    root: &'a mut (dyn Widget + '_),
) -> Option<&'a mut dyn DockingHost> {
    if as_docking_host(root).is_some() {
        return as_docking_host_mut(root);
    }
    let mut found = None;
    root.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = find_docking_host_mut(child);
        }
    });
    found
}

/// Finds an exact workspace instance, including inside embedded MDI
/// windows, modals and viewports.
pub fn find_workspace<'a>(
    root: &'a (dyn Widget + '_),
    id: WidgetId,
) -> Option<&'a DockWorkspaceView> {
    if let Some(workspace) = as_workspace(root) {
        if workspace.id() == id {
            return Some(workspace);
        }
    }
    let mut found = None;
    root.visit_children(&mut |child| {
        if found.is_none() {
            found = find_workspace(child, id);
        }
    });
    found
}

/// Mutable version of [`find_workspace`]; also walks hidden children.
pub fn find_workspace_mut<'a>(
    root: &'a mut (dyn Widget + '_),
    id: WidgetId,
) -> Option<&'a mut DockWorkspaceView> {
    if as_workspace(root).is_some_and(|workspace| workspace.id() == id) {
        return root.as_any_mut().downcast_mut::<DockWorkspaceView>();
    }
    let mut found = None;
    root.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = find_workspace_mut(child, id);
        }
    });
    found
}

/// Mounted tab gesture: `(workspace id, dragged panel)`, including
/// in workspaces inside MDI or compositions.
pub fn active_tab_drag(root: &dyn Widget) -> Option<(WidgetId, PanelId)> {
    if let Some(drag) = as_workspace(root).and_then(DockWorkspaceView::panel_drag) {
        return Some((root.id(), drag.panel.clone()));
    }
    let mut found = None;
    root.visit_children(&mut |child| {
        if found.is_none() {
            found = active_tab_drag(child);
        }
    });
    found
}

/// A panel dropped on another workspace than its own: the host moves it
/// with [`apply_dock_move`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDockMove {
    /// The workspace the panel leaves.
    pub source: WidgetId,
    /// The panel.
    pub panel: PanelId,
    /// Where it was dropped.
    pub landing: DockLanding,
}

iron_thread_store::thread_store! {
    /// A workspace of this thread holds a [`PendingDockMove`].
    static DOCK_MOVE_NOTICE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A workspace recorded a [`PendingDockMove`].
pub(crate) fn note_dock_move() {
    DOCK_MOVE_NOTICE.with(|notice| notice.set(true));
}

/// Whether a workspace recorded a panel dropped on another workspace since
/// the last call: hosts then take the moves with [`take_pending_dock_move`]
/// from each window, without walking the trees when nothing is pending.
pub fn take_dock_move_notice() -> bool {
    DOCK_MOVE_NOTICE.with(|notice| notice.replace(false))
}

/// Takes the first panel dropped on another workspace, in any workspace of
/// the tree.
pub fn take_pending_dock_move(root: &mut dyn Widget) -> Option<PendingDockMove> {
    if let Some(workspace) = root.as_any_mut().downcast_mut::<DockWorkspaceView>() {
        if let Some(found) = workspace.take_pending_dock_move() {
            return Some(found);
        }
    }
    let mut found = None;
    root.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = take_pending_dock_move(child);
        }
    });
    found
}

/// Moves a dropped panel ([`PendingDockMove`]) with its live widget, state
/// and metadata. `destination_root` is the tree of the target workspace when
/// it is in another window; `None` when both are in `source_root`. Both
/// models are validated before anything moves; on an error nothing moved.
pub fn apply_dock_move(
    source_root: &mut dyn Widget,
    destination_root: Option<&mut dyn Widget>,
    request: &PendingDockMove,
) -> Result<(), super::DockMoveError> {
    use super::DockMoveError;
    let (panel, landing) = (&request.panel, request.landing);
    match destination_root {
        Some(destination_root) => {
            let source = find_workspace_mut(source_root, request.source)
                .ok_or(DockMoveError::WorkspaceMissing(request.source))?;
            let destination = find_workspace_mut(destination_root, landing.workspace)
                .ok_or(DockMoveError::WorkspaceMissing(landing.workspace))?;
            source.transfer_panel_to(destination, panel, landing.target_group, landing.zone)
        }
        None => {
            // One tree: plan on shared borrows, then each half in turn.
            let plan = {
                let source = find_workspace(source_root, request.source)
                    .ok_or(DockMoveError::WorkspaceMissing(request.source))?;
                let destination = find_workspace(source_root, landing.workspace)
                    .ok_or(DockMoveError::WorkspaceMissing(landing.workspace))?;
                if find_workspace(source, landing.workspace).is_some() {
                    // The target is inside the source's own panels.
                    return Err(DockMoveError::TargetInsideSource);
                }
                source.plan_transfer(destination, panel, landing.target_group, landing.zone)?
            };
            let widget = find_workspace_mut(source_root, request.source)
                .ok_or(DockMoveError::WorkspaceMissing(request.source))?
                .give_transferred(panel, plan.source_model)?;
            let destination = find_workspace_mut(source_root, landing.workspace)
                .ok_or(DockMoveError::WorkspaceMissing(landing.workspace))?;
            destination.receive_transferred(
                panel,
                widget,
                plan.metadata,
                plan.state,
                plan.target_model,
            );
            Ok(())
        }
    }
}

/// Open menus, lists and modals block native drops until they are closed.
pub fn native_docking_blocked(root: &dyn Widget) -> bool {
    if root.has_open_popup() || root.keyboard_focus_scope().is_some() {
        return true;
    }
    let mut blocked = false;
    root.visit_children(&mut |child| {
        blocked = blocked || native_docking_blocked(child);
    });
    blocked
}

/// Visible docking target under a logical point. Workspaces apply their
/// occlusion policy (MDI windows); widgets with a paint transform
/// (`Widget::last_paint_transform`) map the point through the inverse.
pub fn native_dock_target(
    root: &dyn Widget,
    point: LogicalPoint,
    panel: &PanelId,
    origin: WidgetId,
) -> Option<NativeDockTarget> {
    if let Some(workspace) = as_workspace(root) {
        return workspace.native_dock_target(point, panel, origin);
    }
    let Some(matrix) = root.last_paint_transform() else {
        return children_dock_target(root, point, panel, origin);
    };
    let p = matrix.inverse()?.point(point.x, point.y);
    let mut target = children_dock_target(root, LogicalPoint::new(p[0], p[1]), panel, origin)?;
    target.candidate.preview_rect = matrix.bounds(target.candidate.preview_rect);
    Some(target)
}

/// Children from top to bottom (reverse paint order).
pub(crate) fn children_dock_target(
    root: &dyn Widget,
    point: LogicalPoint,
    panel: &PanelId,
    origin: WidgetId,
) -> Option<NativeDockTarget> {
    let mut children = Vec::new();
    root.visit_children(&mut |child| children.push(child));
    children
        .into_iter()
        .rev()
        .find_map(|child| native_dock_target(child, point, panel, origin))
}

/// Takes the first pending native undocking, with the live widget.
pub fn take_pending_native_undock(root: &mut dyn Widget) -> Option<PendingNativeUndock> {
    if let Some(workspace) = root.as_any_mut().downcast_mut::<DockWorkspaceView>() {
        return workspace.take_pending_native_undock();
    }
    let mut found = None;
    root.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = take_pending_native_undock(child);
        }
    });
    found
}

/// Takes the first pending native transfer (panel + origin).
pub fn take_pending_native_transfer(root: &mut dyn Widget) -> Option<NativePanelTransfer> {
    if let Some(workspace) = root.as_any_mut().downcast_mut::<DockWorkspaceView>() {
        return workspace.take_pending_native_transfer();
    }
    let mut found = None;
    root.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = take_pending_native_transfer(child);
        }
    });
    found
}

/// Whether any workspace in the tree knows the panel (registry or model).
pub fn has_panel_affinity(root: &mut dyn Widget, panel: &PanelId) -> bool {
    if let Some(workspace) = as_workspace(root) {
        return workspace.has_panel_affinity(panel);
    }
    let mut affinity = false;
    root.visit_children_mut(&mut |child| {
        affinity = affinity || has_panel_affinity(child, panel);
    });
    affinity
}

/// Re-docks a panel when its native window closes. See
/// [`try_redock_native_panel`].
pub fn redock_native_panel(
    root: &mut dyn Widget,
    panel: PanelId,
    title: String,
    widget: Box<dyn Widget>,
) -> bool {
    try_redock_native_panel(root, panel, title, widget).is_ok()
}

/// Transactional re-dock: prioritizes the branch with affinity for the panel
/// and returns the live widget if no workspace accepts it.
pub fn try_redock_native_panel(
    root: &mut dyn Widget,
    panel: PanelId,
    title: String,
    widget: Box<dyn Widget>,
) -> Result<(), Box<dyn Widget>> {
    if let Some(workspace) = root.as_any_mut().downcast_mut::<DockWorkspaceView>() {
        return workspace.try_redock_native_panel(panel, title, widget);
    }
    let mut children: Vec<&mut dyn Widget> = Vec::new();
    root.visit_children_mut(&mut |child| children.push(child));
    // Step 1: the child that already has affinity decides on its own.
    if let Some(index) = children
        .iter_mut()
        .position(|child| has_panel_affinity(&mut **child, &panel))
    {
        let child = children.swap_remove(index);
        return try_redock_native_panel(child, panel, title, widget);
    }
    // Step 2: any child that accepts.
    let mut pending = widget;
    for child in children {
        match try_redock_native_panel(child, panel.clone(), title.clone(), pending) {
            Ok(()) => return Ok(()),
            Err(returned) => pending = returned,
        }
    }
    Err(pending)
}

/// Permanently closes an undocked panel, respecting the veto
/// (`can_close`) of the first workspace that accepts it.
pub fn try_close_native_panel(
    root: &mut dyn Widget,
    panel: PanelId,
    title: String,
    widget: Box<dyn Widget>,
) -> Result<(), Box<dyn Widget>> {
    if let Some(workspace) = root.as_any_mut().downcast_mut::<DockWorkspaceView>() {
        return workspace.try_close_native_panel(panel, title, widget);
    }
    let mut children: Vec<&mut dyn Widget> = Vec::new();
    root.visit_children_mut(&mut |child| children.push(child));
    let mut pending = widget;
    for child in children {
        match try_close_native_panel(child, panel.clone(), title.clone(), pending) {
            Ok(()) => return Ok(()),
            Err(returned) => pending = returned,
        }
    }
    Err(pending)
}
