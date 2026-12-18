//! A tab dragged out of a workspace: the workspace is the source of a core
//! drag session ([`iron_engine_core::core::drag_drop`]) with a
//! [`DockPanelDrag`] payload, and every workspace is a target of it.

use super::*;
use crate::docking_ui::drag_drop::DropCandidate;
use crate::docking_ui::host::PendingDockMove;
use iron_engine_core::core::drag_drop::{self, DragEffect, DropHint};

/// Squared distance (dp²) a release must be from the start of the drag to
/// float or tear off the panel: a shorter drag over no target changes nothing.
const FLOAT_TRAVEL_SQ: f32 = 225.0;

impl DockWorkspaceView {
    /// Starts dragging `panel` out of this workspace, with the pointer at
    /// `at`: a drag session of the core whose payload is a
    /// [`DockPanelDrag`]. A tab group starts it once the press travelled the
    /// system's drag threshold. Returns `false` when another drag is in
    /// progress or the panel is not docked here.
    pub fn start_panel_drag(&mut self, panel: &PanelId, at: LogicalPoint) -> bool {
        if self.tab_drag.is_some() || !self.model.contains_panel(panel) {
            return false;
        }
        let title = self
            .registry
            .get_meta(panel)
            .map_or_else(|| panel.as_str().to_owned(), |meta| meta.title.clone());
        let mut drag = DockPanelDrag::new(panel.clone(), title, self.id, at);
        if let Some(group) = self.model.find_panel_group(panel) {
            drag = drag.with_origin(group.id, group.tabs.len());
        }
        if !drag_drop::start_drag(self.id, at, drag.clone().drag_start()) {
            return false;
        }
        self.tab_drag = Some(drag);
        true
    }

    /// The panel this workspace drags, while a tab is dragged out of it.
    pub fn panel_drag(&self) -> Option<&DockPanelDrag> {
        self.tab_drag.as_ref()
    }

    /// Takes the panel of this workspace that was dropped on another
    /// workspace, for the host to move
    /// ([`crate::docking_ui::host::apply_dock_move`]).
    pub fn take_pending_dock_move(&mut self) -> Option<PendingDockMove> {
        self.pending_dock_move.take()
    }

    /// The source side: the pointer while the panel is dragged, and the end
    /// of the session. `None` lets the event go on.
    pub(super) fn panel_drag_source_event(&mut self, event: &DomEvent) -> Option<EventResponse> {
        // A session that ended without telling this workspace (replaced,
        // or ended by its host) leaves no capture behind.
        if !matches!(event.kind, DomEventKind::DragEnd { .. })
            && drag_drop::drag_source() != Some(self.id)
        {
            self.tab_drag = None;
            return None;
        }
        match event.kind {
            DomEventKind::PointerMove { .. } => Some(EventResponse::Consumed),
            DomEventKind::PointerUp { x, y, .. } => {
                // No interaction manager routes the session (the workspace is
                // driven directly): it is its own only target.
                if drag_drop::release_unrouted_drag(self.id) {
                    if let Some(drag) = self.tab_drag.take() {
                        let pos = LogicalPoint::new(x, y);
                        match self.dock_answer(&drag, pos) {
                            Some((candidate, _)) => self.dock_here(&drag, &candidate),
                            None => self.release_without_target(&drag, pos, false),
                        }
                    }
                }
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerCancel
            | DomEventKind::KeyDown {
                key_code: iron_controls::widget_kit::expressive_support::KEY_ESCAPE,
                ..
            } => {
                if drag_drop::release_unrouted_drag(self.id) {
                    self.tab_drag = None;
                }
                Some(EventResponse::Consumed)
            }
            DomEventKind::DragEnd {
                dropped,
                position,
                outside,
                cancelled,
            } => {
                let drag = self.tab_drag.take()?;
                // The session can still be read while the source hears the end.
                let keyboard = drag_drop::drag_mode() == Some(drag_drop::DragMode::Keyboard);
                self.end_keyboard_move(keyboard && cancelled, &drag.title);
                if dropped {
                    // Docked in another workspace: the host moves the panel.
                    if let Some(landing) = drag.landing().filter(|l| l.workspace != self.id) {
                        self.pending_dock_move = Some(PendingDockMove {
                            source: self.id,
                            panel: drag.panel.clone(),
                            landing,
                        });
                        crate::docking_ui::host::note_dock_move();
                    }
                } else if !cancelled && !keyboard {
                    // A keyboard move puts the panel only on a place chosen.
                    self.release_without_target(&drag, position, outside);
                }
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }

    /// The target side: `DragOver`, `DragEnter`, `DragLeave` and `Drop` of a
    /// panel drag over this workspace (the panel of this workspace or of any
    /// other). `None` when the session does not drag a panel, or this
    /// workspace does not take it there.
    pub(super) fn panel_drag_event(&mut self, event: &DomEvent) -> Option<EventResponse> {
        let data = drag_drop::drag_data()?;
        let drag = data.get::<DockPanelDrag>()?;
        let pos = LogicalPoint::new(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::DragOver => {
                let (candidate, target) = self.dock_answer(drag, pos)?;
                drag_drop::accept_drag_with(
                    target,
                    DragEffect::Move,
                    DropHint::area(candidate.preview_rect),
                )
                .then_some(EventResponse::Handled)
            }
            DomEventKind::DragEnter | DomEventKind::DragLeave => Some(EventResponse::Handled),
            DomEventKind::Drop => {
                let (candidate, _) = self.dock_answer(drag, pos)?;
                drag.land(DockLanding {
                    workspace: self.id,
                    target_group: candidate.target_group,
                    zone: candidate.zone,
                });
                if self.drags_here(drag) {
                    self.dock_here(drag, &candidate);
                }
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }

    /// The zone this workspace offers under `pos`, with the widget that
    /// answers for it (the tab group, or the workspace for an outer edge).
    fn dock_answer(
        &self,
        drag: &DockPanelDrag,
        pos: LogicalPoint,
    ) -> Option<(DropCandidate, WidgetId)> {
        if !self.last_rect.contains_point(pos.x, pos.y) {
            return None;
        }
        let candidate = if self.drags_here(drag) {
            drag.calculate_candidate(pos, self.last_rect, &self.group_rects)?
        } else {
            // A panel of another workspace, or of this one coming back from a
            // window of its own: the rules of a native drop
            // (occlusion of the floating windows, a panel it already knows,
            // a dry run on the model).
            if crate::docking_ui::host::native_docking_blocked(self) {
                return None;
            }
            let target = self.native_dock_target(pos, &drag.panel, drag.workspace)?;
            if target.workspace != self.id {
                return None;
            }
            target.candidate
        };
        let target = candidate
            .target_group
            .and_then(|group| {
                self.group_widgets
                    .iter()
                    .find(|(id, _)| *id == group)
                    .map(|(_, widget)| *widget)
            })
            .unwrap_or(self.id);
        Some((candidate, target))
    }

    /// Whether the dragged panel is docked in this workspace (a tab of it).
    pub(super) fn drags_here(&self, drag: &DockPanelDrag) -> bool {
        drag.workspace == self.id && self.model.contains_panel(&drag.panel)
    }

    /// Docks the dragged panel of this workspace at `candidate`.
    pub(super) fn dock_here(&mut self, drag: &DockPanelDrag, candidate: &DropCandidate) {
        if self.apply_noted(DockCommand::DockPanel {
            source_panel: drag.panel.clone(),
            target_group: candidate.target_group,
            zone: candidate.zone,
        }) {
            // Announced only once the model accepted the dock.
            self.announce_panel(&drag.panel, super::keyboard_move::PanelNotice::Docked);
        }
        self.rebuild_widget_tree();
    }

    /// Released over no target at `pos` (the source's window coordinates):
    /// far enough from the start, the panel floats in this workspace, or is
    /// torn off into a window of its own when the release is outside the
    /// workspace (or outside every window, `outside`) and the host opens
    /// native windows.
    fn release_without_target(&mut self, drag: &DockPanelDrag, pos: LogicalPoint, outside: bool) {
        let (dx, dy) = (pos.x - drag.start.x, pos.y - drag.start.y);
        if dx * dx + dy * dy <= FLOAT_TRAVEL_SQ {
            return;
        }
        let source = drag.panel.clone();
        // A native undock only when the host opens native windows;
        // otherwise nothing would take the request and it would block
        // restore and undo.
        if (outside || !self.last_rect.contains_point(pos.x, pos.y))
            && iron_engine_core::core::host_window::native_windows_supported()
        {
            self.pending_undock_to_native = Some((source, drag.title.clone(), pos));
            return;
        }
        // Dropped inside the free area -> floating MDI window. Floating
        // bounds are relative to the workspace, while the pointer is in
        // window coordinates. Keep the window inside the area.
        let bounds = self.float_bounds(pos);
        self.float_panel(source, bounds);
    }
}
