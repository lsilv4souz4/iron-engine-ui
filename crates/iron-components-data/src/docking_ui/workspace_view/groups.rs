//! Rectangles of the tab groups for the drop zones.

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

impl DockWorkspaceView {
    /// Updates the map of tab group rectangles used to compute the drop zones
    pub fn update_group_rects(&mut self, box_map: &LayoutBoxes) {
        let mut groups = Vec::new();
        // DKV-04: later floating windows paint above earlier ones, and every
        // floating window paints above the docked root.
        for win in self.floating_windows.iter().rev() {
            if win.is_minimized {
                continue;
            }
            if let Some(child) = &win.child {
                Self::collect_group_rects_recursive(child.as_ref(), box_map, &mut groups);
            }
        }
        for root in &self.tree_widget {
            Self::collect_group_rects_recursive(root.as_ref(), box_map, &mut groups);
        }
        self.group_rects = groups
            .iter()
            .map(|&(group, rect, _)| (group, rect))
            .collect();
        self.group_widgets = groups.iter().map(|&(group, _, id)| (group, id)).collect();
    }

    /// The tab groups of this workspace under `w`: a workspace nested in a
    /// panel answers for its own groups.
    pub(super) fn collect_group_rects_recursive(
        w: &dyn Widget,
        box_map: &LayoutBoxes,
        out: &mut Vec<(NodeIndex, LayoutRect, WidgetId)>,
    ) {
        if w.downcast_ref::<DockWorkspaceView>().is_some() {
            return;
        }
        if let Some(tg) = w.downcast_ref::<DockTabGroup>() {
            if let Some(r) = box_map.get(&tg.id()) {
                out.push((tg.group_id, *r, tg.id()));
            }
        }
        for child in w.children() {
            Self::collect_group_rects_recursive(child.as_ref(), box_map, out);
        }
    }
}
