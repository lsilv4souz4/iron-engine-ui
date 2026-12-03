//! Ownership-preserving native-panel transactions, independent of a window backend.
use super::{DockWorkspaceView, PanelMetadata};
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::widget::{Widget, WidgetId};
#[derive(Debug, Clone)]
/// Origin of a panel detached into a native window.
pub struct NativePanelOrigin {
    /// Workspace the panel came from.
    pub workspace: WidgetId,
    /// Panel metadata.
    pub metadata: PanelMetadata,
    /// Serialized panel state, if any.
    pub state: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Result of closing a native panel window.
pub enum NativeCloseOutcome {
    /// The panel was re-docked into the workspace.
    Redocked,
    /// The window was closed while the panel was detached.
    ClosedDetached,
}
#[derive(Debug)]
/// Transfer of a panel to a native window.
pub struct NativePanelTransfer {
    /// Origin of the panel.
    pub origin: NativePanelOrigin,
    /// Window title.
    pub title: String,
    /// Logical window position.
    pub position: LogicalPoint,
    /// Content widget of the panel.
    pub widget: Box<dyn Widget>,
}
fn owner(widget: &mut dyn Widget, id: WidgetId) -> Option<&mut DockWorkspaceView> {
    super::host::find_workspace_mut(widget, id)
}
impl NativePanelTransfer {
    /// Explicit cross-workspace docking. Model allocation/target validation occur
    /// before ownership changes; failure returns the entire live transfer.
    pub fn dock_at(
        self,
        root: &mut dyn Widget,
        target: WidgetId,
        group: Option<iron_engine_core::docking::NodeIndex>,
        zone: iron_engine_core::docking::DockZone,
    ) -> Result<(), Box<Self>> {
        if owner(root, self.origin.workspace)
            .is_some_and(|source| source.model.contains_panel(&self.origin.metadata.id))
        {
            return Err(Box::new(self));
        }
        let state = owner(root, self.origin.workspace)
            .and_then(|source| {
                source
                    .registry
                    .get_state(&self.origin.metadata.id)
                    .map(str::to_owned)
            })
            .or_else(|| self.origin.state.clone());
        let Some(destination) = owner(root, target) else {
            return Err(Box::new(self));
        };
        let id = self.origin.metadata.id.clone();
        if destination.model.contains_panel(&id)
            || (destination.registry.get_meta(&id).is_some() && target != self.origin.workspace)
        {
            return Err(Box::new(self));
        }
        let mut candidate = destination.model.clone();
        if candidate
            .apply(iron_engine_core::docking::DockCommand::DockPanel {
                source_panel: id.clone(),
                target_group: group,
                zone,
            })
            .is_err()
        {
            return Err(Box::new(self));
        }
        destination.harvest_live_widgets();
        destination
            .registry
            .register(self.origin.metadata.clone(), self.widget);
        if let Some(state) = state {
            destination.registry.set_state(id.clone(), state);
        }
        destination.model = candidate;
        destination.rebuild_widget_tree();
        if target != self.origin.workspace {
            if let Some(source) = owner(root, self.origin.workspace) {
                source.registry.release_detached(&id);
            }
        }
        Ok(())
    }
}
impl NativePanelOrigin {
    /// Host plumbing: releases the registry reservation of a panel
    /// that was detached to a native window.
    #[doc(hidden)]
    pub fn release_reservation(&self, root: &mut dyn Widget) {
        if let Some(source) = owner(root, self.workspace) {
            if !source.model.contains_panel(&self.metadata.id) {
                source.registry.release_detached(&self.metadata.id);
            }
        }
    }
    /// Indicates whether the detached panel can be closed.
    pub fn can_close_detached(&self) -> bool {
        self.metadata.closable
            && self
                .metadata
                .can_close
                .as_ref()
                .is_none_or(|hook| hook(&self.metadata.id))
    }
    /// Return ONLY to the same workspace instance. A matching PanelId in another
    /// workspace is not an ownership claim. Failure always returns the live widget.
    pub fn try_redock(
        &self,
        root: Option<&mut dyn Widget>,
        title: String,
        widget: Box<dyn Widget>,
    ) -> Result<(), Box<dyn Widget>> {
        let Some(target) = root.and_then(|root| owner(root, self.workspace)) else {
            return Err(widget);
        };
        if target.model.contains_panel(&self.metadata.id) {
            return Err(widget);
        }
        target.try_redock_native_panel(self.metadata.id.clone(), title, widget)
    }
    /// OS close reattaches to a mounted owner. If that owner was unmounted, this
    /// is an explicit close of standalone content and still respects its captured veto.
    pub fn request_close(
        &self,
        root: Option<&mut dyn Widget>,
        title: String,
        widget: Box<dyn Widget>,
    ) -> Result<NativeCloseOutcome, Box<dyn Widget>> {
        if let Some(target) = root.and_then(|root| owner(root, self.workspace)) {
            if target.model.contains_panel(&self.metadata.id) {
                return Err(widget);
            }
            return target
                .try_redock_native_panel(self.metadata.id.clone(), title, widget)
                .map(|()| NativeCloseOutcome::Redocked);
        }
        if self.can_close_detached() {
            drop(widget);
            Ok(NativeCloseOutcome::ClosedDetached)
        } else {
            Err(widget)
        }
    }
}
