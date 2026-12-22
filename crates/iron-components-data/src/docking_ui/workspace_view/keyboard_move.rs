//! Moving a panel with the keyboard (WCAG 2.5.7, dragging movements).
//!
//! The workspace starts a **keyboard drag of the core session**
//! ([`drag_drop::start_keyboard_drag`]) whose payload is the panel's
//! [`DockPanelDrag`], the same payload a pointer drag carries. The
//! interaction manager walks the session's targets with Tab and the arrows,
//! drops with Enter and cancels with Escape; nothing here reads a key.
//!
//! Every workspace of the window lists its **places** as targets when the
//! manager surveys them: the five zones of each tab group, the four outer
//! edges and, in the panel's own workspace, a floating window and (when the
//! host opens windows) a window of its own. A place has no widget: it is a
//! box of the frame under an id the workspace keeps for the session
//! ([`Widget::collect_overlay_hit_boxes`]), and the workspace answers the
//! session's events for it (`DragEnter` announces the place, `Drop` moves
//! the panel there). A foreign workspace offers only the places its model
//! accepts ([`DockWorkspaceView::dock_trial`]).

use super::*;
use crate::docking_ui::drag_drop::{outer_candidate, DropCandidate, GROUP_ZONES, OUTER_ZONES};
use iron_engine_core::core::accessibility::{announce, AccessibleLive};
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::drag_drop::{self, DragEffect, DragMode, DropHint};
use iron_engine_core::docking::model::DockRect;
use iron_engine_core::docking::DockZone;
use iron_engine_core::layout::engine::LayoutBoxes;

/// Where a keyboard move can put the panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PlaceKind {
    /// Docked at `zone` of `group` (`None` for an outer edge).
    Dock {
        group: Option<NodeIndex>,
        zone: DockZone,
    },
    /// In a floating window of its own workspace.
    Float,
    /// Torn off into a window of its own (the host opens it).
    NewWindow,
}

/// One place, as offered to the session.
#[derive(Debug, Clone)]
pub(super) struct KeyboardPlace {
    /// The target id of the place in the session.
    pub(super) id: WidgetId,
    pub(super) kind: PlaceKind,
    /// Where the session rests the chip and highlights the place.
    pub(super) rect: LayoutRect,
    /// The docking candidate of a [`PlaceKind::Dock`].
    candidate: Option<DropCandidate>,
    /// What the screen reader says when the place is chosen.
    label: String,
}

/// The places of this workspace for one keyboard move. The ids stay the
/// same for the whole session (the manager walks from the current target
/// by id); the rectangles follow the layout.
#[derive(Debug, Default)]
pub(super) struct KeyboardPlaces {
    /// The drag the places are for.
    drag: Option<DockPanelDrag>,
    /// The id given to each kind of place in this session.
    ids: Vec<(PlaceKind, WidgetId)>,
    places: Vec<KeyboardPlace>,
}

impl KeyboardPlaces {
    fn id_of(&mut self, kind: PlaceKind) -> WidgetId {
        if let Some(&(_, id)) = self.ids.iter().find(|(k, _)| *k == kind) {
            return id;
        }
        let id = WidgetId::next();
        self.ids.push((kind, id));
        id
    }
}

/// The panel moved by keyboard in the session in progress, if any.
pub(super) fn keyboard_drag() -> Option<DockPanelDrag> {
    if drag_drop::drag_mode() != Some(DragMode::Keyboard) {
        return None;
    }
    drag_drop::drag_data()?.get::<DockPanelDrag>().cloned()
}

impl DockWorkspaceView {
    /// Starts moving `panel` with the keyboard: a keyboard drag of the core
    /// session, with the same payload as a pointer drag. Tab and the arrows
    /// then choose among the places every workspace of the window offers
    /// (the zones of each tab group, the outer edges, a floating window and,
    /// when the host opens windows, a window of its own), each announced;
    /// Enter moves the panel there and Escape cancels. The tab context menu
    /// ("Move Panel") and Ctrl+Shift+M on a focused tab bar call it.
    ///
    /// Returns `false` when another drag is in progress or the panel is not
    /// docked here.
    pub fn start_keyboard_move(&mut self, panel: &PanelId) -> bool {
        if self.tab_drag.is_some() || !self.model.contains_panel(panel) {
            return false;
        }
        let title = self.panel_title(panel);
        let group = self
            .model
            .find_panel_group(panel)
            .map(|g| (g.id, g.tabs.len()));
        // The chip rests on the panel's group until a place is chosen.
        let rest = group
            .and_then(|(id, _)| self.group_rects.iter().find(|(g, _)| *g == id))
            .map_or(self.last_rect, |&(_, rect)| rect);
        let at = LogicalPoint::new(rest.x + rest.width * 0.5, rest.y + rest.height * 0.5);
        let mut drag = DockPanelDrag::new(panel.clone(), title.clone(), self.id, at);
        if let Some((id, tabs)) = group {
            drag = drag.with_origin(id, tabs);
        }
        if !drag_drop::start_keyboard_drag(self.id, at, drag.clone().drag_start()) {
            return false;
        }
        self.tab_drag = Some(drag);
        // The places become boxes of the next frame.
        self.retained.mark(Dirty::PAINT);
        let strings = UiStrings::of(self.locale.get());
        announce(
            fill(strings.drag_picked_up_template, &[title.as_str()]),
            AccessibleLive::Assertive,
        );
        true
    }

    /// The title of `panel` (its id when it has none).
    pub(super) fn panel_title(&self, panel: &PanelId) -> String {
        self.registry
            .get_meta(panel)
            .map_or_else(|| panel.as_str().to_owned(), |meta| meta.title.clone())
    }

    /// The places this workspace offers to the keyboard move of `drag`,
    /// with the rectangles of the last layout.
    pub(super) fn refresh_keyboard_places(&self, drag: &DockPanelDrag) {
        let mut cache = self.keyboard_places.borrow_mut();
        if !cache.drag.as_ref().is_some_and(|d| d.same_drag(drag)) {
            *cache = KeyboardPlaces {
                drag: Some(drag.clone()),
                ..KeyboardPlaces::default()
            };
        }
        cache.places.clear();
        if self.last_rect.is_empty() {
            return;
        }
        let own = self.drags_here(drag);
        if !own
            && (crate::docking_ui::host::native_docking_blocked(self)
                || !self.takes_foreign_panel(&drag.panel, drag.workspace))
        {
            return;
        }
        let strings = UiStrings::of(self.locale.get());
        // A foreign panel's origin group is a group of another model: its
        // index means nothing here.
        let probe;
        let zones_of = if own {
            drag
        } else {
            probe = DockPanelDrag::new(drag.panel.clone(), "", drag.workspace, drag.start);
            &probe
        };
        let mut candidates: Vec<DropCandidate> = Vec::new();
        for &(group, rect) in &self.group_rects {
            candidates.extend(
                GROUP_ZONES
                    .iter()
                    .filter_map(|&zone| zones_of.group_candidate(group, rect, zone)),
            );
        }
        if self.group_rects.is_empty() {
            // An empty workspace: the panel becomes its first group.
            candidates.push(DropCandidate {
                zone: DockZone::CenterTab,
                target_group: None,
                preview_rect: self.last_rect,
            });
        } else {
            candidates.extend(
                OUTER_ZONES
                    .iter()
                    .filter_map(|&zone| outer_candidate(zone, self.last_rect)),
            );
        }
        for candidate in candidates {
            if !own
                && !self.dock_trial(
                    &drag.panel,
                    drag.workspace,
                    candidate.target_group,
                    candidate.zone,
                )
            {
                continue;
            }
            let kind = PlaceKind::Dock {
                group: candidate.target_group,
                zone: candidate.zone,
            };
            let label = self.place_label(strings, candidate.target_group, candidate.zone);
            let id = cache.id_of(kind);
            cache.places.push(KeyboardPlace {
                id,
                kind,
                rect: candidate.preview_rect,
                candidate: Some(candidate),
                label,
            });
        }
        if own {
            let bounds = self.float_bounds(LogicalPoint::new(
                self.last_rect.x + self.last_rect.width * 0.5,
                self.last_rect.y + self.last_rect.height * 0.5,
            ));
            let id = cache.id_of(PlaceKind::Float);
            cache.places.push(KeyboardPlace {
                id,
                kind: PlaceKind::Float,
                rect: LayoutRect::new(
                    self.last_rect.x + bounds.x,
                    self.last_rect.y + bounds.y,
                    bounds.width,
                    bounds.height,
                ),
                candidate: None,
                label: strings.dock_place_float.to_owned(),
            });
            if iron_engine_core::core::host_window::native_windows_supported() {
                let id = cache.id_of(PlaceKind::NewWindow);
                cache.places.push(KeyboardPlace {
                    id,
                    kind: PlaceKind::NewWindow,
                    rect: self.last_rect,
                    candidate: None,
                    label: strings.dock_place_new_window.to_owned(),
                });
            }
        }
    }

    /// How a place is named to the screen reader: the zone and the panel
    /// shown in its group.
    fn place_label(&self, strings: &UiStrings, group: Option<NodeIndex>, zone: DockZone) -> String {
        let shown = group
            .and_then(|g| self.model.find_tab_group(g)?.active_panel().cloned())
            .map(|panel| self.panel_title(&panel))
            .unwrap_or_default();
        let template = match zone {
            DockZone::CenterTab if group.is_none() => return strings.dock_place_empty.to_owned(),
            DockZone::CenterTab => strings.dock_place_tab_template,
            DockZone::Left => strings.dock_place_left_template,
            DockZone::Right => strings.dock_place_right_template,
            DockZone::Top => strings.dock_place_above_template,
            DockZone::Bottom => strings.dock_place_below_template,
            DockZone::OuterLeft => return strings.dock_place_outer_left.to_owned(),
            DockZone::OuterRight => return strings.dock_place_outer_right.to_owned(),
            DockZone::OuterTop => return strings.dock_place_outer_top.to_owned(),
            DockZone::OuterBottom => return strings.dock_place_outer_bottom.to_owned(),
        };
        fill(template, &[shown.as_str()])
    }

    /// The survey of a keyboard move reached this workspace: every place it
    /// offers is a target of the session, in order.
    pub(super) fn answer_keyboard_survey(&self) -> EventResponse {
        let Some(drag) = keyboard_drag() else {
            return EventResponse::Ignored;
        };
        self.refresh_keyboard_places(&drag);
        let places = self.keyboard_places.borrow();
        for place in &places.places {
            // A survey lists every answer; none "wins".
            let _ = drag_drop::accept_drag(place.id, DragEffect::Move);
        }
        if !places.places.is_empty() {
            EventResponse::Handled
        } else {
            EventResponse::Ignored
        }
    }

    /// The places as boxes of this frame, so the session can walk them.
    pub(super) fn collect_keyboard_places(&self, boxes: &mut LayoutBoxes) {
        let Some(drag) = keyboard_drag() else {
            return;
        };
        self.refresh_keyboard_places(&drag);
        for place in &self.keyboard_places.borrow().places {
            boxes.insert(place.id, place.rect);
        }
    }

    /// The place with the target id `id`, while a keyboard move is on.
    pub(super) fn keyboard_place(&self, id: WidgetId) -> Option<KeyboardPlace> {
        let places = self.keyboard_places.borrow();
        places.drag.as_ref()?;
        places.places.iter().find(|p| p.id == id).cloned()
    }

    /// The session's events for one of this workspace's places.
    pub(super) fn keyboard_place_event(
        &mut self,
        place: &KeyboardPlace,
        event: &DomEvent,
    ) -> EventResponse {
        match event.kind {
            DomEventKind::DragEnter => {
                drag_drop::accept_drag_with(place.id, DragEffect::Move, DropHint::area(place.rect));
                let strings = UiStrings::of(self.locale.get());
                announce(
                    fill(strings.drag_over_target_template, &[place.label.as_str()]),
                    AccessibleLive::Assertive,
                );
                EventResponse::Handled
            }
            DomEventKind::DragOver => {
                drag_drop::accept_drag_with(place.id, DragEffect::Move, DropHint::area(place.rect));
                EventResponse::Handled
            }
            DomEventKind::DragLeave => EventResponse::Handled,
            DomEventKind::Drop => {
                let Some(drag) =
                    drag_drop::drag_data().and_then(|data| data.get::<DockPanelDrag>().cloned())
                else {
                    return EventResponse::Ignored;
                };
                self.drop_at_place(&drag, place);
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    /// Moves the panel of `drag` to `place`.
    fn drop_at_place(&mut self, drag: &DockPanelDrag, place: &KeyboardPlace) {
        match (place.kind, &place.candidate) {
            (PlaceKind::Dock { .. }, Some(candidate)) => {
                if self.drags_here(drag) {
                    self.dock_here(drag, candidate);
                } else {
                    // A panel of another workspace: the source hears the
                    // landing at the end of the session and the host moves it.
                    drag.land(DockLanding {
                        workspace: self.id,
                        target_group: candidate.target_group,
                        zone: candidate.zone,
                    });
                }
            }
            (PlaceKind::Float, _) if self.drags_here(drag) => {
                // The place is the window's own rectangle.
                let bounds = DockRect {
                    x: place.rect.x - self.last_rect.x,
                    y: place.rect.y - self.last_rect.y,
                    width: place.rect.width,
                    height: place.rect.height,
                };
                self.float_panel(drag.panel.clone(), bounds);
            }
            (PlaceKind::NewWindow, _) if self.drags_here(drag) => {
                let at = LogicalPoint::new(
                    place.rect.x + place.rect.width * 0.5,
                    place.rect.y + place.rect.height * 0.5,
                );
                self.pending_undock_to_native = Some((drag.panel.clone(), drag.title.clone(), at));
            }
            _ => {}
        }
    }

    /// The keyboard move ended (dropped or cancelled): the places go.
    pub(super) fn end_keyboard_move(&mut self, cancelled: bool, title: &str) {
        let had = self.keyboard_places.get_mut().drag.take().is_some();
        self.keyboard_places.get_mut().places.clear();
        if had && cancelled {
            let strings = UiStrings::of(self.locale.get());
            announce(
                fill(strings.drag_cancelled_template, &[title]),
                AccessibleLive::Polite,
            );
        }
    }

    /// The rectangle (relative to the workspace) of a floating window
    /// opened at `pos` (window coordinates), kept inside the workspace.
    pub(super) fn float_bounds(&self, pos: LogicalPoint) -> DockRect {
        let ws = self.last_rect;
        let (width, height) = (
            400.0f32.min(ws.width.max(1.0)),
            300.0f32.min(ws.height.max(1.0)),
        );
        let max_x = (ws.width - width - 10.0).max(10.0);
        let max_y = (ws.height - height - 10.0).max(10.0);
        DockRect {
            x: (pos.x - ws.x - 100.0).clamp(10.0, max_x),
            y: (pos.y - ws.y - 20.0).clamp(10.0, max_y),
            width,
            height,
        }
    }

    /// Floats `panel` in a window at `bounds` and tells the screen reader.
    pub(super) fn float_panel(&mut self, panel: PanelId, bounds: DockRect) {
        let (width, height) = (bounds.width, bounds.height);
        if self.apply_noted(DockCommand::FloatPanel {
            panel: panel.clone(),
            bounds,
        }) {
            // The creation applies the content minimum too, as
            // `resize_floating` does later.
            if let Some(window) = self.model.floating.last() {
                let id = window.id;
                let _ = self.model.resize_floating(id, width, height);
            }
            self.announce_panel(&panel, PanelNotice::Floated);
        }
        self.rebuild_widget_tree();
    }
}

/// What a panel notice says happened to the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelNotice {
    /// Docked into a group or an edge.
    Docked,
    /// Moved into a floating window.
    Floated,
    /// Torn off into a window of its own.
    TornOff,
}

impl DockWorkspaceView {
    /// Tells the screen reader what happened to `panel`, with its title.
    /// Called only once the model accepted the change.
    pub(super) fn announce_panel(&self, panel: &PanelId, notice: PanelNotice) {
        let strings = UiStrings::of(self.locale.get());
        let template = match notice {
            PanelNotice::Docked => strings.panel_docked_template,
            PanelNotice::Floated => strings.panel_floated_template,
            PanelNotice::TornOff => strings.panel_torn_off_template,
        };
        announce(
            fill(template, &[self.panel_title(panel).as_str()]),
            AccessibleLive::Polite,
        );
    }
}
