//! Key presses no widget, shortcut or command took go to the app.

use super::*;
use iron_engine_core::core::interaction::UnhandledKey;

impl WinitApp {
    /// Called with every key press of the main window that the tree let
    /// through: nothing focused (or a focused widget that ignored the key and
    /// is not editing text), no modal, popover, menu or palette open, and no
    /// menu accelerator, `CommandRegistry` shortcut or F6 routing took it.
    /// It is the last step of the shortcut precedence (modal > palette >
    /// content > `CommandRegistry` > F6 > this handler).
    ///
    /// Return `true` when the app acted on the key (the window redraws).
    /// Typical use: Space or Enter toggle playback, J/K/L shuttle, arrows
    /// step frames, right after the app opens with nothing focused.
    pub fn with_on_unhandled_key(
        mut self,
        handler: impl FnMut(&mut WinitApp, UnhandledKey) -> bool + 'static,
    ) -> Self {
        self.unhandled_key_handler = Some(Box::new(handler));
        self
    }

    /// Old name of [`with_on_unhandled_key`](Self::with_on_unhandled_key).
    #[deprecated(since = "0.2.1", note = "use `with_on_unhandled_key`")]
    pub fn on_unhandled_key(
        self,
        handler: impl FnMut(&mut WinitApp, UnhandledKey) -> bool + 'static,
    ) -> Self {
        self.with_on_unhandled_key(handler)
    }

    /// Delivers one key press to the main window: the `KeyDown`, then its
    /// text (if any), then the [`on_unhandled_key`](Self::with_on_unhandled_key)
    /// handler when neither was taken. `true` if anything handled it.
    pub(super) fn deliver_key_press(&mut self, key_ev: &DomEvent, text: Option<&str>) -> bool {
        let Some(mut input) = self.main_input() else {
            return false;
        };
        let handled = input.key_press(key_ev, text);
        if self.unhandled_key_handler.is_none() {
            return handled;
        }
        let Some(key) = self.root_widget.as_deref().and_then(|root| {
            self.interaction_manager
                .unhandled_key(key_ev, handled, root, &self.box_map)
        }) else {
            return handled;
        };
        let Some(mut handler) = self.unhandled_key_handler.take() else {
            return handled;
        };
        let acted = handler(self, key);
        if self.unhandled_key_handler.is_none() {
            self.unhandled_key_handler = Some(handler);
        }
        handled || acted
    }
}
