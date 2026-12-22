//! Input for test drivers (the MCP server, headless tests): keys with
//! every modifier, touches through the real touch path, whether the app still
//! animates, and a tap on the user's own input for recording a session.

use super::*;
use iron_engine_core::core::accessibility::AccessibilityTreeBuild;

// The input types live in the core, so tools read them without winit.
pub use iron_engine_core::core::user_input::{InputRecorder, UserInput, UserTouch};

impl WinitApp {
    /// A key press and release by legacy key code with any modifiers
    /// (`Shift+Tab`, `Ctrl+Shift+Z`, `Alt+F4`), delivered like
    /// [`inject_key`](Self::inject_key). `true` if a widget took the press.
    pub fn inject_key_with(&mut self, key_code: u32, shift: bool, ctrl: bool, alt: bool) -> bool {
        let down = DomEvent::new(DomEventKind::KeyDown {
            key_code,
            shift,
            ctrl,
            alt,
        })
        .with_modifiers(ctrl, shift, alt);
        // The path of a real key press, the unhandled-key handler included.
        let handled = self.deliver_key_press(&down, None);
        let _ = self.deliver_keyboard(DomEvent::new(DomEventKind::KeyUp { key_code }));
        if handled {
            self.redraw_invalidated = true;
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
        handled
    }

    /// One finger (`finger` tells contacts apart) at logical `at` in `phase`,
    /// through the same path as a real touch on the main window: tap,
    /// long press, one-finger scroll pan and the 48 dp touch targets.
    /// Returns whether the touch was taken.
    pub fn inject_touch(
        &mut self,
        finger: u64,
        phase: iron_engine_core::js::events::GesturePhase,
        at: LogicalPoint,
    ) -> bool {
        use iron_engine_core::js::events::GesturePhase as P;
        let phase = match phase {
            P::Started => winit::event::TouchPhase::Started,
            P::Moved => winit::event::TouchPhase::Moved,
            P::Ended => winit::event::TouchPhase::Ended,
            P::Cancelled => winit::event::TouchPhase::Cancelled,
        };
        let event = WindowEvent::Touch(winit::event::Touch {
            device_id: winit::event::DeviceId::dummy(),
            phase,
            location: winit::dpi::PhysicalPosition::new(
                f64::from(at.x * self.scale_factor),
                f64::from(at.y * self.scale_factor),
            ),
            force: None,
            id: finger,
        });
        let window = self
            .main_window_id
            .or_else(|| self.window.as_ref().map(|w| w.id()))
            .unwrap_or_else(|| WindowId::from(u64::MAX));
        self.native_gesture_event(window, &event)
    }

    /// Whether the last host step animated, or a settle frame of an ended
    /// animation is still owed: the screen may still change by itself.
    pub fn is_animating(&self) -> bool {
        self.was_animating || self.settle_requested || self.animation_deferred
    }

    /// What keeps [`is_animating`](Self::is_animating) true: the widgets whose
    /// tick asked for more, by type, or the part of the host. The first call
    /// starts the notes, so the answer is there from the next step on.
    pub fn animating_by(&mut self) -> Vec<&'static str> {
        let mut by = match &self.animation_holders {
            Some(holders) => holders.clone(),
            None => {
                iron_engine_core::core::dirty::set_tick_owner_tracking(true);
                self.animation_holders = Some(Vec::new());
                Vec::new()
            }
        };
        if self.settle_requested {
            by.push("the settle frame of an ended animation");
        }
        if self.animation_deferred {
            by.push("a frame that waits for the GPU or the display");
        }
        by
    }

    /// Sets (or clears, with `None`) the recorder of the user's own input on
    /// the main window: pointer, buttons, wheel, keys and text. Costs nothing
    /// without a recorder.
    pub fn set_input_recorder(&mut self, recorder: Option<InputRecorder>) {
        self.input_recorder = recorder;
    }

    /// Hands `input` to the recorder, if any. The handler reports native
    /// input; a page host (the web) reports what it delivers for the user.
    pub fn report_user_input(&mut self, input: UserInput) {
        if let Some(recorder) = &mut self.input_recorder {
            recorder(&input);
        }
    }
}

impl WinitApp {
    /// Plays `by` of animation time while a test holds the clock
    /// ([`iron_engine_runtime::conductor::freeze_time`]): the next frames tick animations in
    /// 1/60 s steps until it is used. The window redraws.
    pub fn advance_animations(&mut self, by: std::time::Duration) {
        self.virtual_animation += by;
        self.request_tick_all();
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }

    /// Animation time given by [`advance_animations`](Self::advance_animations)
    /// that frames have not played yet.
    pub fn animation_time_pending(&self) -> bool {
        !self.virtual_animation.is_zero()
    }
}

impl WinitApp {
    /// Forces device pixels per dp (`None`: back to the system's), as a
    /// monitor with another scale would. Layout, text and input follow it;
    /// the window keeps its size in pixels.
    pub fn set_scale_override(&mut self, scale: Option<f32>) {
        self.scale_override = scale.filter(|s| s.is_finite() && (0.25..=8.0).contains(s));
        let system = self
            .window
            .as_ref()
            .map(|w| w.scale_factor() as f32)
            .filter(|s| *s > 0.0)
            .unwrap_or(self.scale_factor);
        self.scale_factor = self.scale_override.unwrap_or(system);
        self.redraw_invalidated = true;
        self.request_tick_all();
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }

    /// Forces accessibility preferences (contrast, text size,
    /// transparency, motion) as the system would set them; the fields left
    /// `None` keep the current ones. They stay when the system's are read
    /// again. Returns whether the theme changed.
    pub fn force_system_preferences(
        &mut self,
        preferences: iron_engine_core::core::theme::SystemUiPreferences,
    ) -> bool {
        let merged = match self.test_preferences {
            Some(old) => iron_engine_core::core::theme::SystemUiPreferences {
                high_contrast: preferences.high_contrast.or(old.high_contrast),
                animations: preferences.animations.or(old.animations),
                transparency: preferences.transparency.or(old.transparency),
                text_scale_percent: preferences.text_scale_percent.or(old.text_scale_percent),
            },
            None => preferences,
        };
        self.test_preferences = Some(merged);
        let changed = self.theme_manager.set_system_preferences(merged);
        if changed {
            self.redraw_invalidated = true;
            self.request_tick_all();
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
        }
        changed
    }

    /// The system asks the app to free memory (Android `onTrimMemory`,
    /// iOS memory warning, the low memory notice of Windows): the same path
    /// as the real notice.
    pub fn simulate_memory_warning(&mut self) {
        self.release_for_low_memory();
    }

    /// A validation fault that comes back on every generation, through
    /// the recovery policy itself: the current generation faults, and so
    /// does each one recovery starts, until the attempt budget is used up.
    /// The host then discards the generation and shows the error screen,
    /// whose "Try again" starts a new one. `false` when no generation is
    /// running (initializing or ready).
    pub fn simulate_gpu_exhausted(&mut self) -> bool {
        let now = iron_engine_core::time::Instant::now();
        let recovery = &self.gpu_recovery;
        let detail = "simulated: a validation fault on every generation";
        let generation = recovery.snapshot().generation;
        if !recovery.report_fault_with_detail(generation, crate::GpuFault::Validation, detail, now)
        {
            return false;
        }
        // Bounded by the policy: each generation spends one attempt.
        while let Some(generation) = recovery.begin_attempt(now) {
            recovery.mark_ready(generation, now);
            recovery.report_fault_with_detail(generation, crate::GpuFault::Validation, detail, now);
        }
        self.main_handle.wake();
        true
    }

    /// The app goes to the background and comes back (hidden, then
    /// shown again), through the same path as an occluded window.
    pub fn simulate_background_and_back(&mut self) {
        self.set_main_occluded(true);
        self.set_main_occluded(false);
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }
}

impl WinitApp {
    /// Where what the screen reader receives differs from what the widgets
    /// declared ([`platform_mismatches`](crate::native_accessibility::platform_mismatches)),
    /// and how many declared nodes were compared. `None` before the first
    /// tree.
    pub fn platform_accessibility_mismatches(&self) -> Option<(usize, Vec<String>)> {
        #[cfg(native_adapter)]
        {
            use crate::native_accessibility::AccessKitExt;
            let tree = self.accessibility_tree.as_ref()?;
            let update = tree.to_accesskit(f64::from(self.scale_factor))?;
            let found = crate::native_accessibility::platform_mismatches(tree, &update);
            Some((tree.nodes.len(), found))
        }
        #[cfg(not(native_adapter))]
        {
            None
        }
    }

    /// What the system's screen reader receives for the main window,
    /// one line per node of the platform tree (AccessKit): role, name, value,
    /// state and actions. `None` without the `native-accessibility` feature
    /// or before the first tree.
    pub fn platform_accessibility_text(&self) -> Option<String> {
        #[cfg(native_adapter)]
        {
            use crate::native_accessibility::AccessKitExt;
            let update = self
                .accessibility_tree
                .as_ref()?
                .to_accesskit(f64::from(self.scale_factor))?;
            let mut out = String::new();
            for (id, node) in &update.nodes {
                out.push_str(&format!("#{} {:?}", id.0, node.role()));
                if let Some(label) = node.label() {
                    out.push_str(&format!(" \"{label}\""));
                }
                if let Some(value) = node.value() {
                    out.push_str(&format!(" = \"{value}\""));
                }
                if let Some(toggled) = node.toggled() {
                    out.push_str(&format!(" toggled={toggled:?}"));
                }
                if node.is_disabled() {
                    out.push_str(" disabled");
                }
                let actions: Vec<&str> = [
                    (accesskit::Action::Click, "click"),
                    (accesskit::Action::Focus, "focus"),
                    (accesskit::Action::Increment, "increment"),
                    (accesskit::Action::Decrement, "decrement"),
                    (accesskit::Action::SetValue, "set_value"),
                    (accesskit::Action::Expand, "expand"),
                    (accesskit::Action::Collapse, "collapse"),
                ]
                .into_iter()
                .filter(|(action, _)| node.supports_action(*action))
                .map(|(_, name)| name)
                .collect();
                if !actions.is_empty() {
                    out.push_str(&format!(" [{}]", actions.join(", ")));
                }
                out.push('\n');
            }
            if let Some(focus) = Some(update.focus) {
                out.push_str(&format!("focus: #{}\n", focus.0));
            }
            Some(out)
        }
        #[cfg(not(native_adapter))]
        {
            None
        }
    }
}

impl WinitApp {
    /// Turns the main window to `landscape` (wider than tall) or
    /// portrait by swapping its width and height, where the platform lets
    /// the app resize it (desktop). `false` without a window.
    /// Where the screen turns instead (Android), the platform is asked
    /// to; resizing a window there did nothing and still answered `true`.
    pub fn request_orientation(&mut self, landscape: bool) -> bool {
        self.request_screen_orientation(if landscape {
            crate::platform::ScreenOrientation::Landscape
        } else {
            crate::platform::ScreenOrientation::Portrait
        })
    }

    /// Asks for `orientation`. Where the screen turns (Android) the
    /// platform does it, `Unspecified` included (the sensor decides again);
    /// on desktop the main window swaps width and height for landscape or
    /// portrait, and `Unspecified` changes nothing. `false` without a window
    /// or when the platform refused.
    pub fn request_screen_orientation(
        &mut self,
        orientation: crate::platform::ScreenOrientation,
    ) -> bool {
        let Some(window) = &self.window else {
            return false;
        };
        let handle = crate::native_queries::window_handle(window).unwrap_or_default();
        match crate::platform::shared()
            .window
            .request_screen_orientation(handle, orientation)
        {
            Ok(()) => return true,
            Err(error) if !error.is_unsupported() => return false,
            Err(_) => {}
        }
        let Some(landscape) = orientation.is_landscape() else {
            return true;
        };
        let size = window.inner_size();
        let (w, h) = (
            size.width as f32 / self.scale_factor,
            size.height as f32 / self.scale_factor,
        );
        if (w > h) == landscape || w == h {
            return true;
        }
        self.request_window_size(h, w)
    }
}

impl WinitApp {
    /// The secondary native windows (undocked panels, tool windows) as
    /// `(id, title)`; the id is what the `secondary_*` methods take.
    pub fn secondary_window_list(&self) -> Vec<(u64, String)> {
        let mut list: Vec<(u64, String)> = self
            .secondary_windows
            .iter()
            .map(|(id, sec)| (u64::from(*id), sec.title.clone()))
            .collect();
        list.sort_by_key(|(id, _)| *id);
        list
    }

    /// The native handle of secondary window `window`, for the
    /// platform's window capture (what the main window's
    /// [`native_window_handle`](Self::native_window_handle) is to it).
    pub fn secondary_native_window_handle(&self, window: u64) -> Option<isize> {
        let sec = self.secondary_windows.get(&WindowId::from(window))?;
        crate::native_queries::window_handle(sec.window.as_ref())
    }

    /// Closes secondary window `window` as its close button does
    /// (a docked panel's workspace may keep it). `true` when it closed.
    pub fn close_secondary_window(&mut self, window: u64) -> bool {
        self.close_secondary(WindowId::from(window))
    }

    /// Minimizes secondary window `window` (`false`: restores it),
    /// as its title bar buttons do; `false` when there is no such window.
    pub fn set_secondary_window_minimized(&mut self, window: u64, minimized: bool) -> bool {
        let Some(sec) = self.secondary_windows.get(&WindowId::from(window)) else {
            return false;
        };
        sec.window.set_minimized(minimized);
        if !minimized {
            request_redraw(&sec.window, &self.diagnostics);
        }
        true
    }

    /// The accessibility tree of secondary window `window`, built now
    /// from its last layout, with its keyboard focus.
    pub fn secondary_window_tree(
        &self,
        window: u64,
    ) -> Option<iron_engine_core::core::accessibility::AccessibilityTree> {
        let sec = self.secondary_windows.get(&WindowId::from(window))?;
        let mut tree =
            iron_engine_core::core::accessibility::AccessibilityTree::build_from_tree_with_hits(
                sec.root_widget.as_ref(),
                &sec.box_map,
                &sec.hit_boxes,
            );
        tree.apply_runtime_focus(sec.interaction_manager.focused_widget);
        Some(tree)
    }

    /// Delivers a semantic action (focus, click...) in secondary window
    /// `window`, as the main window's
    /// [`dispatch_semantic_action`](Self::dispatch_semantic_action) does.
    pub fn dispatch_secondary_action(
        &mut self,
        window: u64,
        action: &iron_engine_core::core::accessibility::SemanticAction,
    ) -> bool {
        let Some(sec) = self.secondary_windows.get_mut(&WindowId::from(window)) else {
            return false;
        };
        let handled = crate::web_bridge::dispatch_semantic_action(
            action,
            &mut sec.root_widget,
            &mut sec.interaction_manager,
            &sec.hit_boxes,
            &sec.box_map,
        );
        if handled {
            sec.tick_pending = true;
            request_redraw(&sec.window, &self.diagnostics);
        }
        handled
    }
}

impl WinitApp {
    /// Scrolls widget `id` into view: the scroll views around it reveal
    /// it, as when keyboard focus reaches it. `false` when nothing scrolled.
    pub fn reveal_widget(&mut self, id: WidgetId) -> bool {
        let Some(root) = &mut self.root_widget else {
            return false;
        };
        if !root.request_keyboard_reveal(id) {
            return false;
        }
        self.request_tick_all();
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
        true
    }
}

impl WinitApp {
    /// How the app rebuilds its screen (new widget instances, as an
    /// autosave or a state change does), for stress tests: with
    /// [`set_stress_rebuild`](Self::set_stress_rebuild) on, the host calls it
    /// every frame, so focus, typing and clicks are tested across rebuilds.
    pub fn with_on_stress_rebuild(mut self, rebuild: impl FnMut(&mut WinitApp) + 'static) -> Self {
        self.stress_rebuild = Some(Box::new(rebuild));
        self
    }

    /// Turns the per-frame rebuild on or off; `false` when the app gave
    /// no [`on_stress_rebuild`](Self::with_on_stress_rebuild).
    pub fn set_stress_rebuild(&mut self, on: bool) -> bool {
        if self.stress_rebuild.is_none() {
            return false;
        }
        self.stress_rebuild_on = on;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
        true
    }

    /// One stress rebuild, when on; the next frame is asked for.
    pub(super) fn run_stress_rebuild(&mut self) {
        if !self.stress_rebuild_on {
            return;
        }
        let Some(mut rebuild) = self.stress_rebuild.take() else {
            return;
        };
        rebuild(self);
        self.stress_rebuild = Some(rebuild);
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
    }
}
