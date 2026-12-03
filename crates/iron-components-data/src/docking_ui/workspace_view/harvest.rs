//! Collects and rebuilds the widgets of tabs and floating windows.

use super::*;

impl DockWorkspaceView {
    /// Collects all existing tab widgets back into the PanelRegistry,
    /// ensuring no widget state is lost when rebuilding the tree
    /// and that pre-existing metadata (closable, dirty, icon, veto) is preserved.
    pub fn harvest_live_widgets(&mut self) {
        let mut harvested = Vec::new();
        for root in &mut self.tree_widget {
            Self::harvest_widgets_recursive(root, &mut harvested);
        }
        for (id, title, content) in harvested {
            if let Some(existing) = self.registry.get_meta_mut(&id) {
                existing.title = title;
                self.registry.set_widget(id, content);
            } else {
                self.registry
                    .register(crate::docking_ui::PanelMetadata::new(id, title), content);
            }
        }
        self.harvest_floating_widgets();
    }

    /// Specifically collects the widgets mounted in floating windows into the PanelRegistry.
    pub fn harvest_floating_widgets(&mut self) {
        let mut harvested = Vec::new();
        for win in &mut self.floating_windows {
            let direct_id = win
                .floating_id
                .and_then(|id| self.model.floating.iter().find(|f| f.id == id))
                .and_then(|f| match &f.root {
                    DockNode::Tabs(group) if group.tabs.len() == 1 => group.tabs.first(),
                    _ => None,
                })
                .filter(|id| self.direct_floating_panels.contains(*id))
                .cloned();
            if let Some(id) = direct_id {
                if let Some(content) = win.child.take() {
                    harvested.push((id, win.title.clone(), content));
                }
                continue;
            }
            if let Some(child) = &mut win.child {
                Self::harvest_widgets_recursive(child, &mut harvested);
            }
        }
        for (id, title, content) in harvested {
            if let Some(existing) = self.registry.get_meta_mut(&id) {
                existing.title = title;
                self.registry.set_widget(id, content);
            } else {
                self.registry
                    .register(crate::docking_ui::PanelMetadata::new(id, title), content);
            }
        }
    }

    pub(super) fn harvest_widgets_recursive(
        w: &mut Box<dyn Widget>,
        out: &mut Vec<(iron_engine_core::docking::PanelId, String, Box<dyn Widget>)>,
    ) {
        if let Some(tg) = w.downcast_mut::<DockTabGroup>() {
            out.extend(tg.harvest_contents());
        }
        for child in w.children_mut() {
            Self::harvest_widgets_recursive(child, out);
        }
    }

    /// Rebuilds the widget tree corresponding to the WorkspaceModel tree,
    /// fully preserving the live components and restoring floating windows.
    pub fn rebuild_widget_tree(&mut self) {
        self.harvest_live_widgets();
        self.tree_widget.clear();
        if let Some(root_node) = &self.model.root {
            let widget = Self::build_node(root_node, &mut self.registry);
            self.tree_widget.push(widget);
        }
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::ALL);
        self.rebuild_floating_windows();
    }

    /// Rebuilds or updates floating windows from the persistent model,
    /// ensuring content is collected and rehydrated even when invoked directly.
    pub fn rebuild_floating_windows(&mut self) {
        self.harvest_floating_widgets();
        let mut new_windows = Vec::new();
        for fl in &self.model.floating {
            if let Some(pos) = self
                .floating_windows
                .iter()
                .position(|w| w.floating_id == Some(fl.id))
            {
                let mut win = self.floating_windows.remove(pos);
                win.title = fl.title.clone();
                win.x = fl.bounds.x;
                win.y = fl.bounds.y;
                win.width = fl.bounds.width;
                win.height = fl.bounds.height;
                win.is_minimized = fl.is_minimized;
                win.is_maximized = fl.is_maximized;
                win.restore_bounds = fl.restore_bounds.map(|r| (r.x, r.y, r.width, r.height));
                let child_widget = Self::build_floating_node(
                    &fl.root,
                    &mut self.registry,
                    &self.direct_floating_panels,
                );
                win.child = Some(child_widget);
                new_windows.push(win);
            } else {
                let child_widget = Self::build_floating_node(
                    &fl.root,
                    &mut self.registry,
                    &self.direct_floating_panels,
                );
                let mut win = Md3InternalWindow::new(
                    &fl.title,
                    fl.bounds.x,
                    fl.bounds.y,
                    fl.bounds.width,
                    fl.bounds.height,
                )
                .with_floating_id(fl.id)
                .with_child_box(child_widget);
                win.is_minimized = fl.is_minimized;
                win.is_maximized = fl.is_maximized;
                win.restore_bounds = fl.restore_bounds.map(|r| (r.x, r.y, r.width, r.height));
                new_windows.push(win);
            }
        }
        for win in self.floating_windows.drain(..) {
            if win.floating_id.is_none() {
                new_windows.push(win);
            }
        }
        // The frames and contents above were written behind the
        // windows' marks.
        for win in &new_windows {
            win.mark_dirty(iron_engine_core::core::dirty::Dirty::ALL);
        }
        self.floating_windows = new_windows;
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::ALL);
    }
}
