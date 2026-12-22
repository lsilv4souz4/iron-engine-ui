//! Constructors, restoration and persistence of `DockWorkspaceView`.

use super::*;

impl DockWorkspaceView {
    /// Move a mounted tab without an intermediate native window. Both models
    /// are validated before touching ownership; no user callbacks run mid-commit.
    pub fn transfer_panel_to(
        &mut self,
        destination: &mut Self,
        panel: &PanelId,
        group: Option<NodeIndex>,
        zone: iron_engine_core::docking::DockZone,
    ) -> Result<(), DockMoveError> {
        let plan = self.plan_transfer(destination, panel, group, zone)?;
        let widget = self.give_transferred(panel, plan.source_model)?;
        destination.receive_transferred(
            panel,
            widget,
            plan.metadata,
            plan.state,
            plan.target_model,
        );
        Ok(())
    }

    /// Validates a transfer of `panel` to `destination` on copies of both
    /// models; nothing changes.
    pub(crate) fn plan_transfer(
        &self,
        destination: &Self,
        panel: &PanelId,
        group: Option<NodeIndex>,
        zone: iron_engine_core::docking::DockZone,
    ) -> Result<TransferPlan, DockMoveError> {
        if self.id == destination.id
            || destination.model.contains_panel(panel)
            || destination.registry.get_meta(panel).is_some()
        {
            return Err(DockMoveError::AlreadyInTarget(panel.clone()));
        }
        let metadata = self
            .registry
            .get_meta(panel)
            .cloned()
            .ok_or_else(|| DockMoveError::MetadataMissing(panel.clone()))?;
        let state = self.registry.get_state(panel).map(str::to_owned);
        let mut source_model = self.model.clone();
        source_model
            .apply(DockCommand::ClosePanel {
                panel: panel.clone(),
            })
            .map_err(DockMoveError::Source)?;
        let mut target_model = destination.model.clone();
        target_model
            .apply(DockCommand::DockPanel {
                source_panel: panel.clone(),
                target_group: group,
                zone,
            })
            .map_err(DockMoveError::Destination)?;
        Ok(TransferPlan {
            metadata,
            state,
            source_model,
            target_model,
        })
    }

    /// The source half of a planned transfer: the live widget leaves.
    pub(crate) fn give_transferred(
        &mut self,
        panel: &PanelId,
        source_model: WorkspaceModel,
    ) -> Result<Box<dyn Widget>, DockMoveError> {
        self.harvest_live_widgets();
        let Some(widget) = self.registry.pop_widget(panel) else {
            self.rebuild_widget_tree();
            return Err(DockMoveError::NotInSource(panel.clone()));
        };
        self.model = source_model;
        if self.tab_drag.take().is_some() {
            iron_engine_core::core::drag_drop::release_unrouted_drag(self.id);
        }
        self.registry.release_detached(panel);
        self.rebuild_widget_tree();
        Ok(widget)
    }

    /// The destination half of a planned transfer: the live widget arrives.
    pub(crate) fn receive_transferred(
        &mut self,
        panel: &PanelId,
        widget: Box<dyn Widget>,
        metadata: crate::docking_ui::PanelMetadata,
        state: Option<String>,
        target_model: WorkspaceModel,
    ) {
        self.harvest_live_widgets();
        self.registry.register(metadata, widget);
        if let Some(state) = state {
            self.registry.set_state(panel.clone(), state);
        }
        self.model = target_model;
        self.rebuild_widget_tree();
        // Announced once the panel is in the model of its new workspace.
        self.announce_panel(panel, super::keyboard_move::PanelNotice::Docked);
    }
    /// Sets whether missing panels are recreated on restore.
    pub fn set_recreate_missing_on_restore(&mut self, enabled: bool) {
        self.recreate_missing_on_restore = enabled;
    }
    /// Restores opaque state before running factories; state is rolled back on failure.
    pub fn restore_snapshot(
        &mut self,
        snapshot: iron_engine_core::docking::WorkspaceSnapshot,
    ) -> Result<(), RestoreLayoutError> {
        let previous = self.registry.states().clone();
        for (id, state) in snapshot.panel_states {
            self.registry
                .set_state(iron_engine_core::docking::PanelId::new(id), state);
        }
        let result = if self.recreate_missing_on_restore {
            self.restore_layout_with_factories(snapshot.model)
        } else {
            self.restore_layout(snapshot.model)
        };
        if result.is_err() {
            *self.registry.states_mut() = previous;
        }
        result
    }
    /// Explicitly reconstruct only unknown panels. Registered but borrowed panels
    /// (including native windows) never qualify. Factory results are staged before
    /// committing; a failure preserves the model and existing widget identities.
    pub fn restore_layout_with_factories(
        &mut self,
        model: WorkspaceModel,
    ) -> Result<(), RestoreLayoutError> {
        model.validate().map_err(RestoreLayoutError::InvalidModel)?;
        if self.tab_drag.is_some() || self.pending_undock_to_native.is_some() {
            return Err(RestoreLayoutError::InteractionInProgress);
        }
        let requested = model.all_panels();
        if let Some(removed) = self
            .model
            .all_panels()
            .into_iter()
            .find(|id| !requested.contains(id))
        {
            return Err(RestoreLayoutError::RemovesLivePanel(removed));
        }
        self.harvest_live_widgets();
        let mut staged = Vec::new();
        let result = (|| {
            for id in requested
                .iter()
                .filter(|id| self.registry.get(id).is_none())
            {
                if self.registry.get_meta(id).is_some() {
                    return Err(RestoreLayoutError::UnavailablePanel(id.clone()));
                }
                staged.push(
                    self.registry
                        .create_missing_panel(id)
                        .map_err(RestoreLayoutError::Factory)?,
                );
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.rebuild_widget_tree();
            return Err(error);
        }
        for (meta, widget) in staged {
            self.registry.register(meta, widget);
        }
        self.model = model;
        self.rebuild_widget_tree();
        Ok(())
    }
    /// Associates a persistence service with the workspace. The layout at
    /// this moment is the "factory layout" of
    /// [`DockPersistenceController::restore_factory`](super::super::DockPersistenceController::restore_factory)
    /// : attach before restoring a saved layout.
    pub fn attach_persistence(
        &mut self,
        controller: super::super::DockPersistenceController,
    ) -> Result<(), super::super::DockPersistenceError> {
        if self.persistence.is_some() {
            return Err(super::super::DockPersistenceError::AlreadyAttached);
        }
        self.persistence = Some(super::super::persistence::DockPersistenceBinding::new(
            controller.clone(),
            self.id,
            self.model.clone(),
        )?);
        // A request queued by the app marks the workspace's tick.
        controller.bind_marks(Some(self.retained.handle()));
        Ok(())
    }
    /// Restores geometry and tabs while retaining the live panel widgets.
    /// A missing/detached native panel rejects the operation instead of duplicating it.
    pub fn restore_layout(&mut self, model: WorkspaceModel) -> Result<(), RestoreLayoutError> {
        model.validate().map_err(RestoreLayoutError::InvalidModel)?;
        if self.tab_drag.is_some() || self.pending_undock_to_native.is_some() {
            return Err(RestoreLayoutError::InteractionInProgress);
        }
        self.harvest_live_widgets();
        if let Some(missing) = model
            .all_panels()
            .into_iter()
            .find(|id| self.registry.get(id).is_none())
        {
            self.rebuild_widget_tree();
            return Err(RestoreLayoutError::UnavailablePanel(missing));
        }
        let requested = model.all_panels();
        if let Some(removed) = self
            .model
            .all_panels()
            .into_iter()
            .find(|id| !requested.contains(id))
        {
            self.rebuild_widget_tree();
            return Err(RestoreLayoutError::RemovesLivePanel(removed));
        }
        self.model = model;
        self.rebuild_widget_tree();
        Ok(())
    }

    /// Creates the workspace view from the model and the registry.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(model: WorkspaceModel, registry: PanelRegistry) -> Self {
        let mut view = Self {
            recreate_missing_on_restore: false,
            persistence: None,
            locale: std::cell::Cell::new(iron_engine_core::locale::Locale::default()),
            direct_floating_panels: std::collections::HashSet::new(),
            id: WidgetId::next(),
            model,
            registry,
            tab_drag: None,
            pending_dock_move: None,
            last_rect: LayoutRect::default(),
            tree_widget: Vec::new(),
            floating_windows: Vec::new(),
            group_rects: Vec::new(),
            group_widgets: Vec::new(),
            pending_undock_to_native: None,
            shared_model: None,
            history: None,
            close_observers: CloseObservers::default(),
            retained: iron_engine_core::core::dirty::RetainedContainer::new(),
            recorded_key: std::cell::Cell::new(None),
            dock_trials: std::cell::RefCell::default(),
            keyboard_places: std::cell::RefCell::default(),
        };

        view.rebuild_widget_tree();
        view
    }

    with_id_builder!();

    /// Uses a model shared between instances.
    pub fn with_shared_model(
        mut self,
        shared: std::sync::Arc<std::sync::Mutex<WorkspaceModel>>,
    ) -> Self {
        self.shared_model = Some(shared);
        self
    }

    /// Syncs the live visual state and returns a faithful JSON snapshot, including panel states.
    pub fn live_snapshot(&mut self) -> iron_engine_core::docking::WorkspaceSnapshot {
        self.sync_state_to_model();
        let mut snap = iron_engine_core::docking::WorkspaceSnapshot::new(self.model.clone());
        for (id, state) in self.registry.states() {
            snap = snap.with_panel_state(id.as_str(), state.clone());
        }
        snap
    }

    /// Adds a floating window to the view.
    pub fn with_floating_window(mut self, window: Md3InternalWindow) -> Self {
        self.add_floating_window(window);
        self
    }

    /// Adds a floating window.
    pub fn add_floating_window(&mut self, window: Md3InternalWindow) {
        self.floating_windows.push(window);
        self.sync_state_to_model();
    }
}

/// A transfer between two workspaces, validated on copies of both models.
pub(crate) struct TransferPlan {
    pub(crate) metadata: crate::docking_ui::PanelMetadata,
    pub(crate) state: Option<String>,
    pub(crate) source_model: WorkspaceModel,
    pub(crate) target_model: WorkspaceModel,
}
