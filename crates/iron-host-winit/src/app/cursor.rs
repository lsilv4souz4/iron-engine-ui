//! The system cursor follows the widget under the pointer.
//!
//! The interaction manager resolves the cursor on every pointer move, press,
//! release and exit ([`InteractionManager::cursor_icon`]); the host maps it
//! to winit's `CursorIcon` and calls `Window::set_cursor` only when it
//! differs from what it last applied, so a still pointer (or a move over the
//! same kind of widget) costs no system call. On the web, winit applies it
//! as the canvas' CSS `cursor`. The resize zones of an undecorated window
//! win over the widgets.
//!
//! The app options for spatial navigation live here too, next to
//! the other per-window input options.

use super::*;
use iron_engine_core::core::cursor::CursorIcon as UiCursor;
use winit::window::CursorIcon;

/// winit's cursor for a widget cursor (the two follow the CSS keywords).
pub(crate) fn winit_cursor(icon: UiCursor) -> CursorIcon {
    match icon {
        UiCursor::Default => CursorIcon::Default,
        UiCursor::Pointer => CursorIcon::Pointer,
        UiCursor::Text => CursorIcon::Text,
        UiCursor::VerticalText => CursorIcon::VerticalText,
        UiCursor::Move => CursorIcon::Move,
        UiCursor::Grab => CursorIcon::Grab,
        UiCursor::Grabbing => CursorIcon::Grabbing,
        UiCursor::NotAllowed => CursorIcon::NotAllowed,
        UiCursor::Wait => CursorIcon::Wait,
        UiCursor::Progress => CursorIcon::Progress,
        UiCursor::Crosshair => CursorIcon::Crosshair,
        UiCursor::Help => CursorIcon::Help,
        UiCursor::ZoomIn => CursorIcon::ZoomIn,
        UiCursor::ZoomOut => CursorIcon::ZoomOut,
        UiCursor::ContextMenu => CursorIcon::ContextMenu,
        UiCursor::Copy => CursorIcon::Copy,
        UiCursor::Alias => CursorIcon::Alias,
        UiCursor::Cell => CursorIcon::Cell,
        UiCursor::ColResize => CursorIcon::ColResize,
        UiCursor::RowResize => CursorIcon::RowResize,
        UiCursor::NResize => CursorIcon::NResize,
        UiCursor::EResize => CursorIcon::EResize,
        UiCursor::SResize => CursorIcon::SResize,
        UiCursor::WResize => CursorIcon::WResize,
        UiCursor::NeResize => CursorIcon::NeResize,
        UiCursor::NwResize => CursorIcon::NwResize,
        UiCursor::SeResize => CursorIcon::SeResize,
        UiCursor::SwResize => CursorIcon::SwResize,
        UiCursor::EwResize => CursorIcon::EwResize,
        UiCursor::NsResize => CursorIcon::NsResize,
        UiCursor::NeswResize => CursorIcon::NeswResize,
        UiCursor::NwseResize => CursorIcon::NwseResize,
    }
}

/// Hands `wanted` to `set` (the window's `set_cursor`) unless `applied`
/// says the window shows it already. Returns whether `set` was called.
pub(crate) fn apply_cursor(
    set: impl FnOnce(CursorIcon),
    applied: &mut Option<CursorIcon>,
    wanted: CursorIcon,
) -> bool {
    if *applied == Some(wanted) {
        return false;
    }
    set(wanted);
    *applied = Some(wanted);
    true
}

impl SecondaryNativeWindow {
    /// Shows the cursor this window's widgets ask for, if it changed.
    pub(super) fn sync_cursor(&mut self) -> bool {
        let wanted = winit_cursor(self.interaction_manager.cursor_icon());
        let window = &self.window;
        apply_cursor(|c| window.set_cursor(c), &mut self.applied_cursor, wanted)
    }
}

impl WinitApp {
    /// Geometric arrow-key navigation (TV and remote-control
    /// style): an arrow key the focused widget does not take moves the focus
    /// to the nearest focusable widget in that direction, inside the active
    /// modal, scrolling it into view. The default follows the platform: on
    /// where it reports a television (Android `UI_MODE_TYPE_TELEVISION`),
    /// off elsewhere, where the arrows keep scrolling. Applies to the main
    /// window and to the native windows opened after the call.
    pub fn with_spatial_navigation(mut self, enabled: bool) -> Self {
        self.interaction_manager.set_spatial_navigation(enabled);
        self
    }

    /// Whether geometric arrow-key navigation is on.
    pub fn spatial_navigation(&self) -> bool {
        self.interaction_manager.spatial_navigation()
    }

    /// The cursor over disabled interactive widgets that have none of
    /// their own, in every window. `None` (the default, as on the native
    /// systems) shows the parent's cursor; `Some(CursorIcon::NotAllowed)` is
    /// the usual opt-in.
    pub fn with_disabled_cursor(mut self, cursor: Option<UiCursor>) -> Self {
        self.interaction_manager.set_disabled_cursor(cursor);
        self
    }

    /// The cursor the main window shows now (the resize arrows on
    /// the edges of an undecorated window, else the widgets' cursor).
    pub fn cursor_icon(&self) -> UiCursor {
        self.title_bar
            .edge_cursor()
            .unwrap_or_else(|| self.interaction_manager.cursor_icon())
    }

    /// Shows the main window's cursor if it changed. True when the system
    /// was called.
    pub(super) fn sync_main_cursor(&mut self) -> bool {
        let wanted = winit_cursor(self.cursor_icon());
        let Some(window) = self.window.as_deref() else {
            return false;
        };
        apply_cursor(|c| window.set_cursor(c), &mut self.applied_cursor, wanted)
    }

    /// The interaction manager of a new native window, with the app's
    /// input options (spatial navigation, cursor over disabled widgets).
    pub(super) fn window_interaction_manager(&self) -> InteractionManager {
        let mut manager = system_interaction_manager();
        manager.set_spatial_navigation(self.interaction_manager.spatial_navigation());
        manager.set_disabled_cursor(self.interaction_manager.disabled_cursor());
        manager
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_widget_cursor_maps_to_the_same_css_keyword() {
        for icon in UiCursor::ALL {
            assert_eq!(winit_cursor(icon).name(), icon.css_name(), "{icon:?}");
        }
    }

    #[test]
    fn the_system_is_called_only_when_the_cursor_changes() {
        let calls = std::cell::RefCell::new(Vec::new());
        let set = |c| calls.borrow_mut().push(c);
        let mut applied = None;
        // Moves over the same kind of widget, then a still pointer.
        for wanted in [
            CursorIcon::Pointer,
            CursorIcon::Pointer,
            CursorIcon::Text,
            CursorIcon::Text,
            CursorIcon::Text,
        ] {
            apply_cursor(set, &mut applied, wanted);
        }
        assert_eq!(*calls.borrow(), vec![CursorIcon::Pointer, CursorIcon::Text]);
        assert_eq!(applied, Some(CursorIcon::Text));
    }

    #[test]
    fn app_options_reach_the_interaction_manager() {
        let app = WinitApp::new("Cursor", 320, 240);
        assert!(
            !app.spatial_navigation(),
            "off by default off a television (desktop)"
        );
        let app = app
            .with_spatial_navigation(true)
            .with_disabled_cursor(Some(UiCursor::NotAllowed));
        assert!(app.spatial_navigation());
        let window = app.window_interaction_manager();
        assert!(window.spatial_navigation());
        assert_eq!(window.disabled_cursor(), Some(UiCursor::NotAllowed));
        assert_eq!(app.cursor_icon(), UiCursor::Default);
    }
}
