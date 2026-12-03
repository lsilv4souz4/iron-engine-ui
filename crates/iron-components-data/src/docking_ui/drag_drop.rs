//! # Drag Docking, Drop Zones and Translucent Preview (Task 14)
//!
//! Controls the active tab/panel drag session, computes docking zones
//! (5 zones per tab group + 4 outer workspace edges), and renders the exact
//! preview on the GPU before the atomic commit on drop.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::docking::{DockZone, NodeIndex, PanelId};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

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

/// Active panel drag session.
#[derive(Debug, Clone)]
pub struct DockDragSession {
    /// Panel being dragged.
    pub panel: PanelId,
    /// Title of the dragged panel.
    pub panel_title: String,
    /// Logical position where the drag started.
    pub start_pos: LogicalPoint,
    /// Current logical pointer position.
    pub current_pos: LogicalPoint,
    /// Active docking candidate under the pointer, if any.
    pub active_candidate: Option<DropCandidate>,
    /// Tab group the panel was dragged out of, and how many tabs it held.
    pub origin_group: Option<(NodeIndex, usize)>,
}

impl DockDragSession {
    /// Creates the panel's drag session, starting at `start_pos`.
    pub fn new(panel: PanelId, title: impl Into<String>, start_pos: LogicalPoint) -> Self {
        Self {
            panel,
            panel_title: title.into(),
            start_pos,
            current_pos: start_pos,
            active_candidate: None,
            origin_group: None,
        }
    }

    /// Records the tab group the panel leaves, so a drop back into it that
    /// changes nothing is not offered as a preview.
    pub fn with_origin(mut self, group: NodeIndex, tab_count: usize) -> Self {
        self.origin_group = Some((group, tab_count));
        self
    }

    /// Updates the pointer position and recomputes the docking candidate.
    pub fn update_pointer(
        &mut self,
        pos: LogicalPoint,
        workspace_rect: LayoutRect,
        group_rects: &[(NodeIndex, LayoutRect)],
    ) {
        self.current_pos = pos;
        self.active_candidate = self.calculate_candidate(pos, workspace_rect, group_rects);
    }

    fn calculate_candidate(
        &self,
        pos: LogicalPoint,
        ws: LayoutRect,
        groups: &[(NodeIndex, LayoutRect)],
    ) -> Option<DropCandidate> {
        if !ws.contains_point(pos.x, pos.y) {
            return None;
        }

        // 1. Outer edges of the workspace
        if pos.x - ws.x < OUTER_EDGE_THRESHOLD_DP {
            return Some(DropCandidate {
                zone: DockZone::OuterLeft,
                target_group: None,
                preview_rect: LayoutRect::new(ws.x, ws.y, ws.width * 0.25, ws.height),
            });
        }
        if (ws.x + ws.width) - pos.x < OUTER_EDGE_THRESHOLD_DP {
            return Some(DropCandidate {
                zone: DockZone::OuterRight,
                target_group: None,
                preview_rect: LayoutRect::new(
                    ws.x + ws.width * 0.75,
                    ws.y,
                    ws.width * 0.25,
                    ws.height,
                ),
            });
        }
        if pos.y - ws.y < OUTER_EDGE_THRESHOLD_DP {
            return Some(DropCandidate {
                zone: DockZone::OuterTop,
                target_group: None,
                preview_rect: LayoutRect::new(ws.x, ws.y, ws.width, ws.height * 0.25),
            });
        }
        if (ws.y + ws.height) - pos.y < OUTER_EDGE_THRESHOLD_DP {
            return Some(DropCandidate {
                zone: DockZone::OuterBottom,
                target_group: None,
                preview_rect: LayoutRect::new(
                    ws.x,
                    ws.y + ws.height * 0.75,
                    ws.width,
                    ws.height * 0.25,
                ),
            });
        }

        // 2. Inner tab groups
        for &(group_id, gr_rect) in groups {
            if gr_rect.contains_point(pos.x, pos.y) {
                let candidate = Self::group_candidate(group_id, gr_rect, pos);
                // A drop that would change nothing is not offered as a preview.
                return (!self.is_null_drop(group_id, candidate.zone)).then_some(candidate);
            }
        }

        None
    }

    /// The zone under `pos` inside a tab group, with its preview rectangle.
    fn group_candidate(
        group_id: NodeIndex,
        gr_rect: LayoutRect,
        pos: LogicalPoint,
    ) -> DropCandidate {
        let rel_x = (pos.x - gr_rect.x) / gr_rect.width.max(1.0);
        let rel_y = (pos.y - gr_rect.y) / gr_rect.height.max(1.0);

        let (zone, preview_rect) = if rel_x < 0.25 {
            (
                DockZone::Left,
                LayoutRect::new(gr_rect.x, gr_rect.y, gr_rect.width * 0.5, gr_rect.height),
            )
        } else if rel_x > 0.75 {
            (
                DockZone::Right,
                LayoutRect::new(
                    gr_rect.x + gr_rect.width * 0.5,
                    gr_rect.y,
                    gr_rect.width * 0.5,
                    gr_rect.height,
                ),
            )
        } else if rel_y < 0.25 {
            (
                DockZone::Top,
                LayoutRect::new(gr_rect.x, gr_rect.y, gr_rect.width, gr_rect.height * 0.5),
            )
        } else if rel_y > 0.75 {
            (
                DockZone::Bottom,
                LayoutRect::new(
                    gr_rect.x,
                    gr_rect.y + gr_rect.height * 0.5,
                    gr_rect.width,
                    gr_rect.height * 0.5,
                ),
            )
        } else {
            (DockZone::CenterTab, gr_rect)
        };

        DropCandidate {
            zone,
            target_group: Some(group_id),
            preview_rect,
        }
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

    /// Draws the drag preview overlay.
    pub fn render_overlay(
        &self,
        workspace_rect: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let ws_clip = workspace_rect.to_array();
        let s = theme.scheme();

        // 1. Translucent preview of the target docking zone
        if let Some(cand) = &self.active_candidate {
            let pr = cand.preview_rect;
            let preview_bg = s.primary.with_alpha(50);
            let preview_border = s.primary.with_alpha(220);

            instances.push(GpuPrimitiveInstance {
                bounds: [pr.x + 2.0, pr.y + 2.0, pr.width - 4.0, pr.height - 4.0],
                clip_bounds: ws_clip,
                corner_radii: [8.0; 4],
                bg_color: preview_bg.to_linear_f32_rgba(),
                state_color: [0.0; 4],
                border_color: preview_border.to_linear_f32_rgba(),
                ripple_data: [0.0; 4],
                shadow_data: [4.0, 0.0, 0.0, 0.0],
                shadow_key: [0.0; 4],
                notch_data: [0.0; 4],
            });
        }

        // 2. Floating chip that follows the user's cursor
        let metrics = theme.ui_metrics();
        let chip_label = metrics.type_style(TypeRole::LabelMedium);
        let chip_w = (iron_engine_core::text::layout::TextLayout::shape_styled(
            &self.panel_title,
            &chip_label,
        )
        .width
            + 28.0)
            .max(140.0)
            .min(workspace_rect.width.max(0.0));
        let chip_h = metrics.row_height(metrics.components().control.chip_height, 20.0, 6.0);
        let chip_x = self.current_pos.x + 12.0;
        let chip_y = self.current_pos.y + 12.0;

        let chip_bg = s.inverse_surface.with_alpha(240);
        let chip_text_color = s.inverse_on_surface;

        instances.push(GpuPrimitiveInstance {
            bounds: [chip_x, chip_y, chip_w, chip_h],
            clip_bounds: ws_clip,
            corner_radii: [16.0; 4],
            bg_color: chip_bg.to_linear_f32_rgba(),
            state_color: [0.0; 4],
            border_color: s.outline.with_alpha(100).to_linear_f32_rgba(),
            ripple_data: [0.0; 4],
            shadow_data: [8.0, 0.0, 0.0, 0.0],
            shadow_key: [0.0; 4],
            notch_data: [0.0; 4],
        });

        text_commands.push(TextDrawCommand::styled(
            iron_engine_core::text::layout::ellipsize_weighted(
                &self.panel_title,
                chip_label.size,
                chip_label.weight,
                (chip_w - 28.0).max(0.0),
            ),
            chip_x + 14.0,
            chip_y + chip_h * 0.5 + baseline_offset(chip_label.size),
            &chip_label,
            chip_text_color.to_linear_f32_rgba(),
            ws_clip,
        ));
    }
}
