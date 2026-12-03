//! B4: the system menu bar. The `Md3MenuBar` with `with_native_menu`
//! publishes the menus; here they are installed by the platform's
//! `NativeMenuBar`, and the activations go back to the UI thread.

use std::sync::{Arc, Mutex};

use iron_components::widgets::menus::native_menu::{
    native_menu_chord, queue_native_menu_action, take_native_menu_update,
};
use iron_engine_core::js::events::{DomEvent, DomEventKind};

use super::scene::request_redraw;
use super::WinitApp;
use crate::log::log_warn;

impl WinitApp {
    /// Installs the menus published since the last installation. After the
    /// layout of each frame; with no new publication it does nothing.
    pub(super) fn sync_native_menu(&mut self) {
        let Some((generation, menus)) = take_native_menu_update(self.native_menu_generation) else {
            return;
        };
        self.native_menu_generation = generation;
        let bar = &crate::platform::shared().menu;
        if !bar.is_supported() {
            return;
        }
        let result = if menus.is_empty() {
            bar.clear()
        } else {
            let actions = self.native_menu_actions.clone();
            let wake = self.main_handle.clone();
            bar.install(
                &menus,
                Arc::new(move |id| {
                    let first = match actions.lock() {
                        Ok(mut queue) => {
                            queue.push(id.to_owned());
                            queue.len() == 1
                        }
                        Err(_) => false,
                    };
                    if first {
                        wake.wake();
                    }
                }),
            )
        };
        if let Err(error) = result {
            log_warn!("system menu bar: {error}");
        }
    }

    /// Delivers the system menu activations: items with a shortcut repeat the
    /// shortcut through the keyboard (a focused field receives ⌘C before the menu); the
    /// others go to the bar, which fires them on the next `tick`.
    pub(super) fn drain_native_menu_actions(&mut self) {
        let ids = match self.native_menu_actions.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => return,
        };
        for id in ids {
            self.native_menu_activated(&id);
        }
    }

    /// One activation of the system menu item `id`, as the platform reports
    /// it. Public for headless tests.
    pub fn native_menu_activated(&mut self, id: &str) {
        match native_menu_chord(id) {
            Some(chord) => {
                let key_ev = DomEvent::new(DomEventKind::KeyDown {
                    key_code: chord.key.vk(),
                    shift: chord.shift,
                    ctrl: chord.ctrl,
                    alt: chord.alt,
                })
                .with_modifiers(chord.ctrl, chord.shift, chord.alt);
                self.deliver_key_press(&key_ev, None);
            }
            None => queue_native_menu_action(id),
        }
        // No user input armed the tick visit: without it the bar would only
        // see the item at the next key or scroll (found on the Mac, C1).
        self.request_tick_all();
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }
}

/// Queue of the activations coming from the system, shared with the callback.
pub(super) type NativeMenuActions = Arc<Mutex<Vec<String>>>;
