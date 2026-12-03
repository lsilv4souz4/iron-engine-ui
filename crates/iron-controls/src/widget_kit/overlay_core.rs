//! Shared overlay core.
//!
//! `Md3Modal`, the sheets (`Md3BottomSheet`/`Md3SideSheet`), the
//! `Md3NavigationDrawer` and the `Md3Popover` used to repeat the same pieces: trapped
//! focus scope, scrim, overlay event routing and "light dismiss"
//! (Escape or a click outside closes). This module keeps a single copy; the
//! subtle differences between callers become parameters.
//!
//! `Md3Popover` was not moved to `PopupHost`: it opens on focus/hover of the
//! anchor, also closes on a `PointerDown` outside and returns focus only when the
//! content had it, behaviors the host does not have. It uses only
//! [`light_dismiss`] and [`is_escape`] from here.
//!
//! Nothing here runs per frame beyond what the callers already did.

use crate::widget_kit::prelude::*;
use iron_engine_core::core::interaction::KeyboardFocusScope;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::js::events::{DomEvent, DomEventKind};

/// A pointer hover event (move, enter, leave).
// Shared with iron-components.
#[doc(hidden)]
pub fn is_hover(event: &DomEvent) -> bool {
    matches!(
        event.kind,
        DomEventKind::PointerMove { .. } | DomEventKind::PointerEnter | DomEventKind::PointerLeave
    )
}

/// Events that end an interaction already in course (blur, cancel, leave):
/// they always reach the widget that started it, even under a modal.
// Shared with iron-components.
#[doc(hidden)]
pub fn is_lifecycle(event: &DomEvent) -> bool {
    matches!(
        event.kind,
        DomEventKind::Blur | DomEventKind::PointerCancel | DomEventKind::PointerLeave
    )
}

/// Escape pressed (key down).
// Shared with iron-components.
#[doc(hidden)]
pub fn is_escape(event: &DomEvent) -> bool {
    KeyCode::from_event(event) == Some(KeyCode::Escape)
}

/// Which pointer events count as a dismissing press outside the surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Shared with iron-components.
#[doc(hidden)]
pub enum DismissOn {
    /// Only `Click` (modal, sheet, drawer).
    Click,
    /// `PointerDown` or `Click` (popover).
    PressOrClick,
}

/// A pointer press outside every rectangle of `inside`.
// Shared with iron-components.
#[doc(hidden)]
pub fn light_dismiss(event: &DomEvent, on: DismissOn, inside: &[LayoutRect]) -> bool {
    let press = match on {
        DismissOn::Click => matches!(event.kind, DomEventKind::Click),
        DismissOn::PressOrClick => {
            matches!(
                event.kind,
                DomEventKind::Click | DomEventKind::PointerDown { .. }
            )
        }
    };
    press
        && !inside
            .iter()
            .any(|r| r.contains_point(event.client_x, event.client_y))
}

/// The full-viewport scrim: black at `alpha` (clamped to 0..=1).
// Shared with iron-components.
#[doc(hidden)]
pub fn scrim(clip: LayoutRect, alpha: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: clip.to_array(),
        clip_bounds: clip.to_array(),
        bg_color: [0.0, 0.0, 0.0, alpha.clamp(0.0, 1.0)],
        ..Default::default()
    }
}

/// The focus trap of an open overlay: every semantic widget of `content`
/// (an inner scope declared by the content wins). `include_owner` also puts
/// the overlay itself first in the cycle (the sheets do; the modal doesn't).
// Shared with iron-components.
#[doc(hidden)]
pub fn trap_scope(
    owner: WidgetId,
    content: &dyn Widget,
    include_owner: bool,
) -> KeyboardFocusScope {
    let mut scope = iron_engine_core::core::keyboard::FocusTrap::new(owner).scope(content);
    if include_owner && scope.owner == owner {
        scope.members.insert(0, owner);
    }
    scope
}

/// Event for something below an open modal overlay (neither the overlay nor
/// its content): lifecycle events still reach `base`, hover is ignored (the
/// scrim's hit box already keeps the pointer off the page) and the rest is
/// swallowed when it aims at the page; a target outside the page is left to
/// the widgets beside the modal.
// Shared with iron-components.
#[doc(hidden)]
pub fn route_below_modal(
    base: &mut dyn Widget,
    target: WidgetId,
    event: &DomEvent,
    r: LayoutRect,
) -> EventResponse {
    if is_lifecycle(event) {
        return base.dispatch_event_to_target(target, event, r);
    }
    if is_hover(event) {
        return EventResponse::Ignored;
    }
    // A target outside the page the modal covers sits beside it (a
    // snackbar on the overlay above the modals, which won the hit test):
    // the event goes on to it instead of being swallowed here.
    if iron_engine_core::core::widget::find_widget(base, target).is_none() {
        return EventResponse::Ignored;
    }
    EventResponse::Consumed
}

/// Event for something in the page under an open modal overlay whose
/// own open order is `own_stamp` ([`Widget::modal_stamp`]). When the page
/// holds a modal opened later (it is on top, whatever its place in the
/// tree), the event goes down to it untouched: its buttons, scrim and close
/// button must work. Otherwise [`route_below_modal`] applies.
// Shared with iron-components.
#[doc(hidden)]
pub fn route_under_modal(
    base: &mut dyn Widget,
    own_stamp: u64,
    target: WidgetId,
    event: &DomEvent,
    r: LayoutRect,
) -> EventResponse {
    if base.top_modal_stamp() > own_stamp {
        return base.dispatch_event_to_target(target, event, r);
    }
    route_below_modal(base, target, event, r)
}

/// Event for the content of a closed overlay: only lifecycle events reach it
/// (to finish an interaction that started while it was open).
// Shared with iron-components.
#[doc(hidden)]
pub fn route_closed_content(
    content: &mut dyn Widget,
    target: WidgetId,
    event: &DomEvent,
    r: LayoutRect,
) -> EventResponse {
    if is_lifecycle(event) {
        content.dispatch_event_to_target(target, event, r)
    } else {
        EventResponse::Ignored
    }
}
