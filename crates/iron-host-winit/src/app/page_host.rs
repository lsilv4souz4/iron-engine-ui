//! Entry points for a page host (browser): text, keys, IME and semantic actions.

use super::*;
/// Entry points for a page host (the browser). They
/// are meant to run inside jobs posted through [`WinitApp::main_handle`] (see
/// [`host_job`]), so every input still goes through the main conductor queue.
impl WinitApp {
    /// Observer of text-widget focus and caret position (the page host moves a
    /// hidden `<input>` there). Replaces the previous one.
    pub fn with_ime_observer(mut self, observer: crate::web_bridge::ImeObserver) -> Self {
        self.page_bridge.ime = Some(observer);
        self
    }
    /// Observer of the semantic tree. The tree is built only while `switch`
    /// is on, and the observer is called when a frame changed it (and once
    /// after the switch is turned on); a host that never turns it on pays
    /// nothing. See [`SemanticsObserver`](crate::web_bridge::SemanticsObserver).
    pub fn with_semantics_observer(
        mut self,
        switch: crate::web_bridge::SemanticsSwitch,
        observer: crate::web_bridge::SemanticsObserver,
    ) -> Self {
        self.page_bridge.semantics =
            Some(crate::web_bridge::SemanticsListener::new(switch, observer));
        self
    }
    /// One more semantic-tree observer, kept next to the one of
    /// [`with_semantics_observer`](Self::with_semantics_observer) (which
    /// still replaces only its own slot). Built only while `switch` is on.
    pub fn add_semantics_observer(
        mut self,
        switch: crate::web_bridge::SemanticsSwitch,
        observer: crate::web_bridge::SemanticsObserver,
    ) -> Self {
        self.page_bridge
            .extra_semantics
            .push(crate::web_bridge::SemanticsListener::new(switch, observer));
        self
    }

    /// Observer called after each frame of the main window, with the
    /// native window handle, the scale factor and whether an overlay is open
    /// (used to place native child windows such as an embedded WebView).
    /// Several observers can be added; none runs while the app is idle.
    pub fn with_frame_observer(mut self, observer: crate::web_bridge::FrameObserver) -> Self {
        self.page_bridge.frame_observers.push(observer);
        self
    }

    /// Native handle of the main window (HWND on Windows, X11 window id
    /// on X11, content NSView on macOS; `None` on Wayland), once it exists.
    pub fn native_window_handle(&self) -> Option<isize> {
        self.window
            .as_deref()
            .and_then(crate::native_queries::window_handle)
    }

    pub(super) fn notify_frame_observers(&mut self, overlay_open: bool) {
        if self.page_bridge.frame_observers.is_empty() {
            return;
        }
        let info = crate::web_bridge::HostFrameInfo {
            native_window: self.native_window_handle(),
            scale_factor: self.scale_factor as f64,
            overlay_open,
        };
        for observer in &mut self.page_bridge.frame_observers {
            observer(&info);
        }
    }

    pub(super) fn deliver_keyboard(&mut self, event: DomEvent) -> bool {
        let Some(root) = &mut self.root_widget else {
            return false;
        };
        let response = self.interaction_manager.dispatch_keyboard_event(
            &event,
            root,
            &self.hit_boxes,
            &self.box_map,
        );
        let handled = response != EventResponse::Ignored;
        // Only the key category or the text length is recorded.
        match &event.kind {
            DomEventKind::KeyDown {
                key_code,
                ctrl,
                alt,
                ..
            } => self.telemetry_key(*key_code, *ctrl, *alt, handled),
            DomEventKind::TextInput(text) => self.telemetry_text(text.chars().count(), handled),
            _ => {}
        }
        if handled {
            self.redraw_invalidated = true;
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
        handled
    }
    /// Committed text from the page's input method or soft keyboard, as the
    /// desktop's `Ime::Commit` delivers it. `true` if a widget took it.
    pub fn inject_text_commit(&mut self, text: String) -> bool {
        self.deliver_keyboard(crate::web_bridge::text_commit(text))
    }
    /// A key press and release by legacy key code (8 Backspace, 13 Enter,
    /// 46 Delete), for soft keyboards that report editing keys only as input
    /// events. Delivered in order with [`inject_text_commit`](Self::inject_text_commit).
    pub fn inject_key(&mut self, key_code: u32, ctrl: bool) -> bool {
        let down = DomEvent::new(DomEventKind::KeyDown {
            key_code,
            shift: false,
            ctrl,
            alt: false,
        });
        let handled = self.deliver_keyboard(down);
        let _ = self.deliver_keyboard(DomEvent::new(DomEventKind::KeyUp { key_code }));
        handled
    }
    /// A wheel turn at logical `at` (`dy` positive scrolls up), delivered to
    /// the widget under that point. `true` when handled.
    ///
    /// This runs the code of a real wheel turn, not a copy of it: the
    /// pointer is taken to `at` (where it is when a user turns the wheel
    /// there), the tree is asked for one visit, as the window handler asks for
    /// every `MouseWheel`, and the handler of the real wheel runs, with the
    /// held modifiers.
    pub fn inject_wheel(&mut self, at: LogicalPoint, dx: f32, dy: f32) -> bool {
        self.last_cursor_logical = at;
        self.request_tick_all();
        self.wheel_at_cursor(dx, dy)
    }
    /// System back (the Android Back button or gesture): closes the open modal
    /// (sheet, dialog, menu), as Escape would. Returns `false` when there is
    /// none, so the platform can do its own back (leave the screen or app).
    pub fn system_back(&mut self) -> bool {
        let Some(root) = &mut self.root_widget else {
            return false;
        };
        if !root.dismiss_active_modal() {
            return false;
        }
        self.request_tick_all();
        self.redraw_invalidated = true;
        if let Some(window) = &self.window {
            request_redraw(window.as_ref(), &self.diagnostics);
        }
        true
    }
    /// Where a system Back that nothing in the app takes goes. On
    /// (the default on Android), it goes to the platform, which does its
    /// own Back: the NativeActivity finishes or moves to the background. Off
    /// (the default elsewhere), it goes on to the widgets as the browser
    /// Back key, where a router's view walks its timeline.
    pub fn with_platform_back(mut self, on: bool) -> Self {
        self.platform_back = on;
        self
    }
    /// Whether a system Back that nothing takes goes to the platform
    /// (see [`with_platform_back`](Self::with_platform_back)).
    pub fn platform_back(&self) -> bool {
        self.platform_back
    }
    /// A press of the system Back key (Android's Back button, the
    /// `BrowserBack` key), as the key handler routes it. First
    /// [`system_back`](Self::system_back): the open modal, then whatever the
    /// root takes (a router's view: its modal route, the embedded page's own
    /// history, then the stack). When nothing takes it, the answer says
    /// where it goes by [`platform_back`](Self::platform_back); at a
    /// router's root the navigator's `ExitApp` arrives here as
    /// [`SystemBackKey::ToPlatform`] on Android.
    pub fn system_back_key(&mut self) -> SystemBackKey {
        if self.system_back() {
            SystemBackKey::Handled
        } else if self.platform_back {
            SystemBackKey::ToPlatform
        } else {
            SystemBackKey::ToWidgets
        }
    }
    /// Predictive Back (Android 14+ `OnBackAnimationCallback`): the Back
    /// gesture is at `progress` (0 to 1). The modal on top previews its exit,
    /// shrinking toward its edge; the gesture ends with [`Self::system_back`]
    /// (committed) or [`Self::system_back_cancel`]. Returns `false` when no
    /// modal previews it, so the platform shows its own back preview.
    pub fn system_back_progress(&mut self, progress: f32) -> bool {
        self.predictive_back(Some(progress))
    }
    /// The predictive Back gesture was cancelled: the modal goes back to its
    /// full size.
    pub fn system_back_cancel(&mut self) -> bool {
        self.predictive_back(None)
    }
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        let Some(root) = &mut self.root_widget else {
            return false;
        };
        if !root.predictive_back(progress) {
            return false;
        }
        self.request_tick_all();
        self.redraw_invalidated = true;
        if let Some(window) = &self.window {
            request_redraw(window.as_ref(), &self.diagnostics);
        }
        true
    }
    /// The widget with the keyboard focus on the main window, if any. The
    /// page's text bridge checks it before applying text that waited in the
    /// queue, so text typed for one field never lands in another.
    pub fn focused_widget(&self) -> Option<WidgetId> {
        self.interaction_manager.focused_widget
    }
    /// Composition text in progress, as `Ime::Preedit`; empty text clears it.
    pub fn inject_ime_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) -> bool {
        self.deliver_keyboard(crate::web_bridge::preedit(text, cursor))
    }
    /// Delivers a semantic action (focus, click, increment...) to the main
    /// window's tree and redraws if a widget handled it.
    pub fn dispatch_semantic_action(
        &mut self,
        action: &iron_engine_core::core::accessibility::SemanticAction,
    ) -> bool {
        if !self.lifecycle.is_active() {
            return false;
        }
        let Some(root) = &mut self.root_widget else {
            return false;
        };
        let handled = crate::web_bridge::dispatch_semantic_action(
            action,
            root,
            &mut self.interaction_manager,
            &self.hit_boxes,
            &self.box_map,
        );
        self.telemetry_accessibility(Some(action.target()), handled);
        if handled {
            self.redraw_invalidated = true;
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
        handled
    }
}

/// Where the host sent a press of the system Back key
/// ([`WinitApp::system_back_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemBackKey {
    /// The app took it: a modal closed, or the root went back (a router's
    /// modal route, its embedded page, its stack).
    Handled,
    /// Nothing took it, and the platform does its own Back: on Android the
    /// key event is reported unhandled, and the NativeActivity finishes or
    /// moves to the background.
    ToPlatform,
    /// Nothing took it as Back, and it goes on to the widgets as a key press
    /// (the desktop: a router's view walks its timeline with it).
    ToWidgets,
}
