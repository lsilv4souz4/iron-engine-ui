//! # Drag docking: drop zones of a dragged panel
//!
//! A tab dragged out of its group is a drag session of the core
//! ([`iron_engine_core::core::drag_drop`]) whose payload is a
//! [`DockPanelDrag`]. The workspace that holds the tab is the source; every
//! workspace under the pointer, in this window or in another window of the
//! app, is a target: it answers `DragOver` with the zone under the pointer
//! (5 zones per tab group, 4 outer workspace edges) as the session's
//! [`DropHint`](iron_engine_core::core::drag_drop::DropHint), which the
//! session paints in the target's window together with the chip that
//! follows the pointer. The drop docks the panel there; a release over no
//! target floats it, or tears it off into a window of its own when the
//! release is outside the workspace and the host opens windows
//! (`DragEnd::outside`).

use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::drag_drop::{DragData, DragEffect, DragPreview, DragStart};
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::docking::{DockZone, NodeIndex, PanelId};
use iron_engine_core::layout::engine::LayoutRect;
use std::cell::Cell;
use std::rc::Rc;

/// Material 3 default from IronDesign `ComponentMetrics::dock`.
pub const OUTER_EDGE_THRESHOLD_DP: f32 = md3_design::ComponentMetrics::MATERIAL3
    .dock
    .outer_edge_threshold;

/// A candidate drop zone with its corresponding preview rectangle.
#[derive(Debug, Clone)]
pub struct DropCandidate {
    /// Target docking zone of the drag.
    pub zone: DockZone,
    /// Target tab group, when the docking is into an existing group.
    pub target_group: Option<NodeIndex>,
    /// Docking preview rectangle.
    pub preview_rect: LayoutRect,
}

/// Where a dragged panel was dropped: the workspace that took it, the tab
/// group (none for an outer edge or an empty workspace) and the zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockLanding {
    /// The workspace that took the drop.
    pub workspace: WidgetId,
    /// Target tab group, when the docking is into an existing group.
    pub target_group: Option<NodeIndex>,
    /// Docking zone.
    pub zone: DockZone,
}

/// The payload of a panel drag: the drag session's data while a tab is
/// dragged (read it with `drag_data()?.get::<DockPanelDrag>()`).
#[derive(Debug, Clone)]
pub struct DockPanelDrag {
    /// Panel being dragged.
    pub panel: PanelId,
    /// Title of the dragged panel (the label of the session).
    pub title: String,
    /// The workspace the panel is dragged out of (the session's source).
    pub workspace: WidgetId,
    /// Logical position where the drag started, in the source's window.
    pub start: LogicalPoint,
    /// Tab group the panel was dragged out of, and how many tabs it held.
    pub origin_group: Option<(NodeIndex, usize)>,
    /// Shared by every copy of the payload: the target writes where it took
    /// the panel, the source reads it at the end of the drag.
    landing: Rc<Cell<Option<DockLanding>>>,
}

impl DockPanelDrag {
    /// The drag of `panel` out of `workspace`, started at `start`.
    pub fn new(
        panel: PanelId,
        title: impl Into<String>,
        workspace: WidgetId,
        start: LogicalPoint,
    ) -> Self {
        Self {
            panel,
            title: title.into(),
            workspace,
            start,
            origin_group: None,
            landing: Rc::default(),
        }
    }

    /// Records the tab group the panel leaves, so a drop back into it that
    /// changes nothing is not offered.
    pub fn with_origin(mut self, group: NodeIndex, tab_count: usize) -> Self {
        self.origin_group = Some((group, tab_count));
        self
    }

    /// Where the panel was dropped, once a target took it.
    pub fn landing(&self) -> Option<DockLanding> {
        self.landing.get()
    }

    /// A target records where it took the panel.
    pub(crate) fn land(&self, landing: DockLanding) {
        self.landing.set(Some(landing));
    }

    /// The drag session of this payload: a move, labelled with the title,
    /// shown as the session's chip.
    pub fn drag_start(self) -> DragStart {
        let label = self.title.clone();
        DragStart::new(DragData::new(self).with_label(label))
            .with_effects(DragEffect::Move)
            .with_preview(DragPreview::Chip)
    }

    /// Whether `other` is a copy of this payload (the same drag session).
    pub(crate) fn same_drag(&self, other: &DockPanelDrag) -> bool {
        Rc::ptr_eq(&self.landing, &other.landing)
    }

    /// The docking candidate under `pos` in a workspace at `ws` with these
    /// tab groups (in hit order), or `None` where a drop changes nothing.
    pub fn calculate_candidate(
        &self,
        pos: LogicalPoint,
        ws: LayoutRect,
        groups: &[(NodeIndex, LayoutRect)],
    ) -> Option<DropCandidate> {
        if !ws.contains_point(pos.x, pos.y) {
            return None;
        }

        // 1. Outer edges of the workspace
        let edge = if pos.x - ws.x < OUTER_EDGE_THRESHOLD_DP {
            Some(DockZone::OuterLeft)
        } else if (ws.x + ws.width) - pos.x < OUTER_EDGE_THRESHOLD_DP {
            Some(DockZone::OuterRight)
        } else if pos.y - ws.y < OUTER_EDGE_THRESHOLD_DP {
            Some(DockZone::OuterTop)
        } else if (ws.y + ws.height) - pos.y < OUTER_EDGE_THRESHOLD_DP {
            Some(DockZone::OuterBottom)
        } else {
            None
        };
        if let Some(edge) = edge {
            return outer_candidate(edge, ws);
        }

        // 2. Inner tab groups
        let &(group_id, gr_rect) = groups
            .iter()
            .find(|(_, r)| r.contains_point(pos.x, pos.y))?;
        self.group_candidate(group_id, gr_rect, group_zone_at(gr_rect, pos))
    }

    /// The candidate of `zone` of the tab group `group_id` drawn at
    /// `gr_rect`, or `None` where a drop changes nothing (or `zone` is an
    /// outer edge).
    pub fn group_candidate(
        &self,
        group_id: NodeIndex,
        gr_rect: LayoutRect,
        zone: DockZone,
    ) -> Option<DropCandidate> {
        let LayoutRect {
            x,
            y,
            width: w,
            height: h,
        } = gr_rect;
        let preview_rect = match zone {
            DockZone::Left => LayoutRect::new(x, y, w * 0.5, h),
            DockZone::Right => LayoutRect::new(x + w * 0.5, y, w * 0.5, h),
            DockZone::Top => LayoutRect::new(x, y, w, h * 0.5),
            DockZone::Bottom => LayoutRect::new(x, y + h * 0.5, w, h * 0.5),
            DockZone::CenterTab => gr_rect,
            _ => return None,
        };
        // A drop that would change nothing is not offered as a preview.
        (!self.is_null_drop(group_id, zone)).then_some(DropCandidate {
            zone,
            target_group: Some(group_id),
            preview_rect,
        })
    }

    /// True when dropping the dragged tab on `zone` of `group` would change
    /// nothing: the centre of its own group only selects the tab, and an edge of
    /// its own group fails when the tab is alone there.
    fn is_null_drop(&self, group: NodeIndex, zone: DockZone) -> bool {
        match self.origin_group {
            Some((origin, tab_count)) if origin == group => match zone {
                DockZone::CenterTab => true,
                DockZone::Left | DockZone::Right | DockZone::Top | DockZone::Bottom => {
                    tab_count <= 1
                }
                _ => false,
            },
            _ => false,
        }
    }
}

/// The zones of a tab group, in the order the keyboard walks them.
pub(crate) const GROUP_ZONES: [DockZone; 5] = [
    DockZone::CenterTab,
    DockZone::Left,
    DockZone::Right,
    DockZone::Top,
    DockZone::Bottom,
];

/// The outer edges of a workspace, in the order the keyboard walks them.
pub(crate) const OUTER_ZONES: [DockZone; 4] = [
    DockZone::OuterLeft,
    DockZone::OuterRight,
    DockZone::OuterTop,
    DockZone::OuterBottom,
];

/// The candidate of the outer edge `zone` of a workspace at `ws` (`None`
/// for a zone of a group).
pub(crate) fn outer_candidate(zone: DockZone, ws: LayoutRect) -> Option<DropCandidate> {
    let LayoutRect {
        x,
        y,
        width: w,
        height: h,
    } = ws;
    let preview_rect = match zone {
        DockZone::OuterLeft => LayoutRect::new(x, y, w * 0.25, h),
        DockZone::OuterRight => LayoutRect::new(x + w * 0.75, y, w * 0.25, h),
        DockZone::OuterTop => LayoutRect::new(x, y, w, h * 0.25),
        DockZone::OuterBottom => LayoutRect::new(x, y + h * 0.75, w, h * 0.25),
        _ => return None,
    };
    Some(DropCandidate {
        zone,
        target_group: None,
        preview_rect,
    })
}

/// The zone of a tab group drawn at `gr_rect` under `pos`: a quarter on each
/// side splits the group, the middle adds a tab.
fn group_zone_at(gr_rect: LayoutRect, pos: LogicalPoint) -> DockZone {
    let rel_x = (pos.x - gr_rect.x) / gr_rect.width.max(1.0);
    let rel_y = (pos.y - gr_rect.y) / gr_rect.height.max(1.0);
    if rel_x < 0.25 {
        DockZone::Left
    } else if rel_x > 0.75 {
        DockZone::Right
    } else if rel_y < 0.25 {
        DockZone::Top
    } else if rel_y > 0.75 {
        DockZone::Bottom
    } else {
        DockZone::CenterTab
    }
}
