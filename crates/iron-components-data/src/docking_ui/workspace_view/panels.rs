//! Opening and focusing of panels and operations on tabs.

use super::*;

impl DockWorkspaceView {
    /// Tries to open a panel or focus it. If insertion into the model fails (e.g. ID exhaustion),
    /// ownership of the widget is returned intact without partial mutation of the registry or the model.
    pub fn try_open_or_focus_panel(
        &mut self,
        metadata: crate::docking_ui::PanelMetadata,
        content: Box<dyn Widget>,
    ) -> Result<(), Box<dyn Widget>> {
        let panel_id = metadata.id.clone();
        if self.model.contains_panel(&panel_id) {
            let _ = self.model.apply(DockCommand::SelectTab {
                panel: panel_id.clone(),
            });
            self.model.focused_panel = Some(panel_id.clone());
            self.registry.set_widget(panel_id, content);
            self.sync_active_tabs_from_model();
            Ok(())
        } else {
            let target_group = self.model.root.as_ref().and_then(|r| {
                fn find_first_group(
                    node: &DockNode,
                ) -> Option<iron_engine_core::docking::NodeIndex> {
                    match node {
                        DockNode::Tabs(g) => Some(g.id),
                        DockNode::Split { first, .. } => find_first_group(first),
                    }
                }
                find_first_group(r)
            });

            if self
                .model
                .apply(DockCommand::DockPanel {
                    source_panel: panel_id.clone(),
                    target_group,
                    zone: iron_engine_core::docking::DockZone::CenterTab,
                })
                .is_err()
            {
                return Err(content);
            }

            self.registry.register(metadata, content);
            let _ = self.model.apply(DockCommand::SelectTab {
                panel: panel_id.clone(),
            });
            self.model.focused_panel = Some(panel_id);
            self.rebuild_widget_tree();
            Ok(())
        }
    }

    /// Opens a panel or focuses it if it already exists in the workspace.
    pub fn open_or_focus_panel(
        &mut self,
        metadata: crate::docking_ui::PanelMetadata,
        content: Box<dyn Widget>,
    ) {
        let _ = self.try_open_or_focus_panel(metadata, content);
    }

    pub(super) fn build_node(node: &DockNode, registry: &mut PanelRegistry) -> Box<dyn Widget> {
        match node {
            DockNode::Tabs(group) => {
                let mut tab_widget = DockTabGroup::new(group.id, group.tabs.clone());
                if let Some(active) = group.tabs.get(group.active_tab) {
                    tab_widget.active_tab = Some(active.clone());
                }
                for tab_id in &group.tabs {
                    if let Some(meta) = registry.get_meta(tab_id).cloned() {
                        tab_widget.set_metadata(tab_id.clone(), meta);
                    }
                    if let Some(content) = registry.pop_widget(tab_id) {
                        tab_widget.add_tab_content(tab_id.clone(), content);
                    }
                }
                Box::new(tab_widget)
            }
            DockNode::Split {
                id,
                axis,
                ratio,
                first,
                second,
                min_first_dp,
                min_second_dp,
            } => {
                let w1 = Self::build_node(first, registry);
                let w2 = Self::build_node(second, registry);
                let split = DockSplitView::new(*axis, w1, w2)
                    .with_split_id(*id)
                    .with_ratio(*ratio)
                    .with_min_sizes(*min_first_dp, *min_second_dp);
                Box::new(split)
            }
        }
    }

    /// Cycles to the next tab in the workspace (Ctrl+Tab).
    pub fn cycle_tab(&mut self, forward: bool) -> Option<iron_engine_core::docking::PanelId> {
        let res = self.model.cycle_active_tab(forward);
        if res.is_some() {
            self.sync_active_tabs_from_model();
        }
        res
    }

    /// Closes the currently active tab (Ctrl+W) and restructures the workspace if needed, respecting the application's veto.
    pub fn close_active_tab(&mut self) -> Option<iron_engine_core::docking::PanelId> {
        let to_close = self.model.active_panel_id()?;
        // A vetoed close is a normal outcome reported by the return value.
        if !self.registry.can_close(&to_close) {
            return None;
        }
        // The model decides first; the notice goes out only once the close holds
        // . The widget tree is rebuilt after the notice, so ancestors still hear it.
        self.model
            .apply(DockCommand::ClosePanel {
                panel: to_close.clone(),
            })
            .ok()?;
        self.announce_panel_closed(&to_close, iron_engine_core::core::close::CloseReason::User);
        self.rebuild_widget_tree();
        Some(to_close)
    }

    /// Syncs the active tab in each DockTabGroup from the WorkspaceModel.
    pub fn sync_active_tabs_from_model(&mut self) {
        let mut floating_active = HashMap::new();
        for window in &self.model.floating {
            Self::collect_model_active_tabs(&window.root, &mut floating_active);
        }
        for window in &mut self.floating_windows {
            if let Some(child) = &mut window.child {
                Self::sync_tabs_recursive(child, &floating_active);
            }
        }
        if let Some(root_node) = &self.model.root {
            let mut model_active = HashMap::new();
            Self::collect_model_active_tabs(root_node, &mut model_active);

            for root in &mut self.tree_widget {
                Self::sync_tabs_recursive(root, &model_active);
            }
        }
    }

    pub(super) fn sync_tabs_recursive(
        w: &mut Box<dyn Widget>,
        model_active: &HashMap<NodeIndex, iron_engine_core::docking::PanelId>,
    ) {
        if let Some(tg) = w.downcast_mut::<DockTabGroup>() {
            if let Some(active_panel) = model_active.get(&tg.group_id) {
                tg.select_tab(active_panel.clone());
            }
        }
        for child in w.children_mut() {
            Self::sync_tabs_recursive(child, model_active);
        }
    }

    pub(super) fn collect_model_active_tabs(
        node: &DockNode,
        out: &mut HashMap<NodeIndex, iron_engine_core::docking::PanelId>,
    ) {
        match node {
            DockNode::Split { first, second, .. } => {
                Self::collect_model_active_tabs(first, out);
                Self::collect_model_active_tabs(second, out);
            }
            DockNode::Tabs(group) => {
                if let Some(active) = group.active_panel() {
                    out.insert(group.id, active.clone());
                }
            }
        }
    }

    /// Processes the pending tab actions and applies them to the model.
    pub fn poll_and_apply_tab_actions(&mut self) {
        let mut actions = Vec::new();
        for root in &mut self.tree_widget {
            Self::poll_actions_recursive(root, &mut actions);
        }
        for win in &mut self.floating_windows {
            if let Some(child) = &mut win.child {
                Self::poll_actions_recursive(child, &mut actions);
            }
        }

        let mut closed_any = false;
        for action in actions {
            match action {
                crate::docking_ui::tab_group::TabAction::Select(panel) => {
                    let _ = self.model.apply(DockCommand::SelectTab {
                        panel: panel.clone(),
                    });
                    self.model.focused_panel = Some(panel);
                }
                crate::docking_ui::tab_group::TabAction::Close(panel) => {
                    if self.registry.can_close(&panel)
                        && self.apply_noted(DockCommand::ClosePanel {
                            panel: panel.clone(),
                        })
                    {
                        // Announced only after the model confirms the close.
                        self.announce_panel_closed(
                            &panel,
                            iron_engine_core::core::close::CloseReason::User,
                        );
                        closed_any = true;
                    }
                }
                crate::docking_ui::tab_group::TabAction::StartDrag { panel, origin } => {
                    let title = panel.as_str().to_string();
                    let pos = LogicalPoint::new(origin.0 as f32, origin.1 as f32);
                    let mut session = DockDragSession::new(panel.clone(), title, pos);
                    if let Some(group) = self.model.find_panel_group(&panel) {
                        session = session.with_origin(group.id, group.tabs.len());
                    }
                    self.drag_session = Some(session);
                }
            }
        }
        if closed_any {
            self.rebuild_widget_tree();
        }
    }
}

impl DockWorkspaceView {
    /// Registers an observer of every close notice that reaches this dock:
    /// its own panels (the notice key is the panel id) and any component
    /// inside them that announced a close (see [`iron_engine_core::core::close`]).
    pub fn on_close_notice(
        &mut self,
        observer: impl Fn(&iron_engine_core::core::close::CloseNotice) + 'static,
    ) {
        self.close_observers.0.push(std::rc::Rc::new(observer));
    }

    /// Tells the panel's ancestors, up to this dock, that it is closing. Runs
    /// before the panel leaves the tree, so the tab group and splits that held
    /// it still hear it.
    pub(super) fn announce_panel_closed(
        &mut self,
        panel: &iron_engine_core::docking::PanelId,
        reason: iron_engine_core::core::close::CloseReason,
    ) {
        use iron_engine_core::core::close::{deliver_close, deliver_close_at, CloseNotice};
        let Some((holder, source)) = self.panel_holder(panel) else {
            return;
        };
        let notice = CloseNotice::new(source.unwrap_or(holder), reason)
            .with_reach(self.registry.close_reach(panel))
            .with_key(panel.as_str());
        let this: &mut dyn Widget = self;
        if source.is_some() && deliver_close(this, &notice) {
            return;
        }
        deliver_close_at(self, holder, &notice);
    }

    /// Tells the screen reader that `panel` was docked into a group,
    /// with its title. Queued through the announcer like every other notice.
    pub(super) fn announce_panel_docked(&self, panel: &iron_engine_core::docking::PanelId) {
        let title = self
            .registry
            .get_meta(panel)
            .map_or_else(|| panel.as_str().to_string(), |meta| meta.title.clone());
        let text = iron_engine_core::locale::UiStrings::of(self.locale.get())
            .panel_docked_template
            .replace("{0}", &title);
        iron_engine_core::core::accessibility::announce(
            text,
            iron_engine_core::core::accessibility::AccessibleLive::Polite,
        );
    }

    /// The tab group holding `panel` and, when it is mounted, the panel's own
    /// widget id.
    fn panel_holder(
        &self,
        panel: &iron_engine_core::docking::PanelId,
    ) -> Option<(WidgetId, Option<WidgetId>)> {
        fn find(
            w: &dyn Widget,
            panel: &iron_engine_core::docking::PanelId,
        ) -> Option<(WidgetId, Option<WidgetId>)> {
            if let Some(tg) = w.downcast_ref::<DockTabGroup>() {
                if tg.tabs.contains(panel) {
                    let source = if tg.active_tab.as_ref() == Some(panel) {
                        tg.active_content.first().map(|c| c.id())
                    } else {
                        tg.tab_contents.get(panel).map(|c| c.id())
                    };
                    return Some((tg.id(), source));
                }
            }
            let mut found = None;
            w.visit_children(&mut |child| {
                if found.is_none() {
                    found = find(child, panel);
                }
            });
            found
        }
        let this: &dyn Widget = self;
        find(this, panel)
    }
}
