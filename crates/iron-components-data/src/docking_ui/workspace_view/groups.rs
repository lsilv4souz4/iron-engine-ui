//! Rectangles of the tab groups for the drop zones.

use super::*;

impl DockWorkspaceView {
    /// Updates the map of tab group rectangles used to compute the drop zones
    pub fn update_group_rects(&mut self, box_map: &HashMap<WidgetId, LayoutRect>) {
        self.group_rects.clear();
        // DKV-04: later floating windows paint above earlier ones, and every
        // floating window paints above the docked root.
        for win in self.floating_windows.iter().rev() {
            if win.is_minimized {
                continue;
            }
            if let Some(child) = &win.child {
                Self::collect_group_rects_recursive(child.as_ref(), box_map, &mut self.group_rects);
            }
        }
        for root in &self.tree_widget {
            Self::collect_group_rects_recursive(root.as_ref(), box_map, &mut self.group_rects);
        }
    }

    pub(super) fn collect_group_rects_recursive(
        w: &dyn Widget,
        box_map: &HashMap<WidgetId, LayoutRect>,
        out: &mut Vec<(NodeIndex, LayoutRect)>,
    ) {
        if let Some(tg) = w.downcast_ref::<DockTabGroup>() {
            if let Some(r) = box_map.get(&tg.id()) {
                out.push((tg.group_id, *r));
            }
        }
        for child in w.children() {
            Self::collect_group_rects_recursive(child.as_ref(), box_map, out);
        }
    }
}
