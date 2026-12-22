//! Visibility of the native windows: suspension, resumption, occlusion and restoration of the surfaces.

use super::*;

/// How long a hidden window keeps its swapchain, so that hiding and showing it
/// in a row costs nothing.
const HIDDEN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

impl WinitApp {
    /// `observer` hears the app come to the foreground, go to the
    /// background (minimized, hidden, another app on top) or be suspended
    /// (Android and iOS stop it; the web page is hidden). Each change once,
    /// on the UI thread. For code outside the interface that must stop with
    /// the app: audio, video playback, sensors, network polling.
    pub fn with_lifecycle_observer(mut self, observer: LifecycleObserver) -> Self {
        self.lifecycle_observer = Some(observer);
        self
    }

    /// Reports `phase` to the guardian (memory) and, when it changed, to the
    /// lifecycle observer.
    pub(super) fn note_phase(&mut self, phase: iron_engine_runtime::guardian::AppPhase) {
        iron_engine_runtime::guardian::app_phase(phase);
        // Out of the foreground the system may stop the app: no hang there.
        iron_engine_runtime::observe::set_hang_active(matches!(
            phase,
            iron_engine_runtime::guardian::AppPhase::Foreground
        ));
        if self.lifecycle_phase.replace(phase) != Some(phase) {
            if let Some(observer) = &mut self.lifecycle_observer {
                observer(phase);
            }
        }
    }

    /// Returns the lifecycle state of the native window.
    pub fn native_lifecycle(&self) -> &crate::lifecycle::NativeWindowLifecycle {
        &self.lifecycle
    }

    // Occluded is unsupported on some desktop backends (including Windows).
    // Sample native visibility on events/host steps; never spin a polling timer.
    pub(super) fn sync_native_visibility(&mut self) {
        let mut restored = false;
        if let Some(win) = &self.window {
            let active = self.lifecycle.is_active();
            let size = super::gpu::surface_size(win);
            let resized = self.width != size.width || self.height != size.height;
            self.width = size.width;
            self.height = size.height;
            self.lifecycle.resize(size.width, size.height);
            self.lifecycle
                .update_visibility(win.is_minimized(), super::headless::shown(win));
            if active && !self.lifecycle.is_active() {
                self.save_pipeline_cache();
                // In the background the system may end the process.
                self.save_state_in_background();
                self.touch_router.clear();
                // Minimized or hidden: the app is in the background.
                self.note_phase(iron_engine_runtime::guardian::AppPhase::Background);
                self.surface.park(self.gpu.as_ref());
                self.ctrl_pressed = false;
                self.shift_pressed = false;
                self.alt_pressed = false;
                self.super_pressed = false;
                if let Some(root) = &mut self.root_widget {
                    self.interaction_manager.pause_input(root, &self.box_map);
                }
                self.hit_boxes.clear();
                self.box_map.clear();
            }
            if !active && self.lifecycle.is_active() {
                self.note_phase(iron_engine_runtime::guardian::AppPhase::Foreground);
                self.observe.note_shown();
            }
            restored |= (!active || resized) && self.lifecycle.is_active();
        }
        for sec in self.secondary_windows.values_mut() {
            let active = sec.lifecycle.is_active();
            let size = super::gpu::surface_size(&sec.window);
            let resized = sec.width != size.width || sec.height != size.height;
            sec.width = size.width;
            sec.height = size.height;
            sec.lifecycle.resize(size.width, size.height);
            sec.lifecycle.update_visibility(
                sec.window.is_minimized(),
                super::headless::shown(&sec.window),
            );
            if active && !sec.lifecycle.is_active() {
                sec.touch_router.clear();
                sec.surface.park(self.gpu.as_ref());
                sec.ctrl_pressed = false;
                sec.shift_pressed = false;
                sec.alt_pressed = false;
                sec.super_pressed = false;
                sec.interaction_manager
                    .pause_input(&mut sec.root_widget, &sec.box_map);
                sec.hit_boxes.clear();
                sec.box_map.clear();
            }
            restored |= (!active || resized) && sec.lifecycle.is_active();
        }
        if restored {
            self.restore_native_surfaces();
        }
    }

    /// A window hidden for [`HIDDEN_GRACE`] (a tray app, a launcher) gives back
    /// its swapchain, the largest part of the memory that has its size.
    /// Shown again, it becomes active and
    /// [`restore_native_surfaces`](Self::restore_native_surfaces) recreates
    /// the surface; until its first frame the window shows the theme's
    /// background. A window shown again sooner comes back with its content.
    ///
    /// The kept frame of the partial repaint stays: the allocator does not
    /// return its block to the system, and making it again took a larger one
    /// (32 MB more while shown, measured on D3D12).
    ///
    /// Not for a minimized window: its swapchain is the preview of the
    /// taskbar and Alt+Tab. Returns when to look again.
    pub(super) fn release_hidden_windows(
        &mut self,
        now: crate::HostInstant,
    ) -> Option<crate::HostInstant> {
        let mut next = None;
        let mut released = false;
        let mut due = |hidden: bool, since: &mut Option<crate::HostInstant>| {
            if !hidden {
                *since = None;
                return false;
            }
            let at = *since.get_or_insert(now) + HIDDEN_GRACE;
            if now < at {
                next = Some(next.map_or(at, |n: crate::HostInstant| n.min(at)));
                return false;
            }
            released = true;
            true
        };
        let hidden = |window: &Window| super::headless::shown(window) == Some(false);
        let main = self.surface.is_open() && self.window.as_deref().is_some_and(hidden);
        if due(main, &mut self.hidden_since) {
            self.surface.close();
        }
        for sec in self.secondary_windows.values_mut() {
            let is_hidden = sec.surface.is_open() && hidden(&sec.window);
            if due(is_hidden, &mut sec.hidden_since) {
                sec.surface.close();
            }
        }
        if let (true, Some(gpu)) = (released, &self.gpu) {
            gpu.collect_freed();
        }
        // Every surface gone means the last window has been hidden for the
        // whole grace.
        if self.release_hidden_gpu
            && self.gpu.is_some()
            && !self.surface.is_open()
            && !self.secondary_windows.values().any(|w| w.surface.is_open())
            && self.window_open_requests.is_empty()
            && self.every_window_hidden()
        {
            self.rest_gpu();
        }
        next
    }

    /// The main window exists and no window of the app is on screen.
    /// A minimized window counts as on screen.
    pub(super) fn every_window_hidden(&self) -> bool {
        let hidden = |window: &Window| super::headless::shown(window) == Some(false);
        self.window.as_deref().is_some_and(hidden)
            && self.secondary_windows.values().all(|w| hidden(&w.window))
    }

    /// Drop surfaces before returning from winit's Suspended callback. Widgets,
    /// GPU pipelines and panel ownership remain intact; transient input is cancelled.
    pub fn suspend_native_windows(&mut self) {
        if let Some(window) = &self.window {
            self.gpu_governor.cancel_waiter(window.id().into());
        }
        for id in self.secondary_windows.keys() {
            self.gpu_governor.cancel_waiter((*id).into());
        }
        self.cancel_native_panel_drag();
        // Pipelines compiled since the first frame (effects, video).
        self.save_pipeline_cache();
        // A suspended app may be ended without another event.
        self.save_state_in_background();
        self.lifecycle.suspend();
        self.touch_router.clear();
        self.acquire_gate.reset();
        self.surface.close();
        self.surface.park(self.gpu.as_ref());
        self.ctrl_pressed = false;
        self.shift_pressed = false;
        self.alt_pressed = false;
        self.super_pressed = false;
        if let Some(root) = &mut self.root_widget {
            self.interaction_manager.pause_input(root, &self.box_map);
        }
        self.hit_boxes.clear();
        self.box_map.clear();
        for secondary in self.secondary_windows.values_mut() {
            secondary.lifecycle.suspend();
            secondary.touch_router.clear();
            secondary.surface.close();
            secondary.surface.park(self.gpu.as_ref());
            secondary.ctrl_pressed = false;
            secondary.shift_pressed = false;
            secondary.alt_pressed = false;
            secondary.super_pressed = false;
            secondary
                .interaction_manager
                .pause_input(&mut secondary.root_widget, &secondary.box_map);
            secondary.hit_boxes.clear();
            secondary.box_map.clear();
        }
        self.was_animating = false;
    }

    /// Resume existing windows without reconstructing their widgets. Surface
    /// failures remain recoverable on a later resume/resize/visibility event.
    pub fn resume_native_windows(&mut self) {
        self.lifecycle.resume();
        if let Some(win) = &self.window {
            let size = super::gpu::surface_size(win);
            self.width = size.width;
            self.height = size.height;
            self.scale_factor = self
                .scale_override
                .unwrap_or(super::window_input::system_scale(win.scale_factor()));
            self.lifecycle.resize(size.width, size.height);
            self.lifecycle
                .update_visibility(win.is_minimized(), super::headless::shown(win));
        }
        for secondary in self.secondary_windows.values_mut() {
            secondary.lifecycle.resume();
            let size = super::gpu::surface_size(&secondary.window);
            secondary.width = size.width;
            secondary.height = size.height;
            secondary.scale_factor =
                super::window_input::system_scale(secondary.window.scale_factor());
            secondary.lifecycle.resize(size.width, size.height);
            secondary.lifecycle.update_visibility(
                secondary.window.is_minimized(),
                super::headless::shown(&secondary.window),
            );
        }
        self.restore_native_surfaces();
        self.redraw_invalidated = true;
        self.accessibility_screen_changed();
    }

    /// The windows came back to the screen (resume, or the main
    /// view back in its window after a full-screen modal). Each bridge sends
    /// its whole tree on the next frame and then posts ScreenChanged, so a
    /// screen reader or XCTest does not keep the tree from before.
    pub(super) fn accessibility_screen_changed(&mut self) {
        #[cfg(native_adapter)]
        {
            if let Some(adapter) = &mut self.native_accessibility {
                adapter.screen_changed();
            }
            for secondary in self.secondary_windows.values_mut() {
                if let Some(adapter) = &mut secondary.native_accessibility {
                    adapter.screen_changed();
                }
            }
        }
    }

    /// Records whether the window is occluded by other windows.
    pub fn set_native_occluded(&mut self, id: WindowId, occluded: bool) {
        // A window never shown is never covered.
        if super::headless::is_headless() {
            return;
        }
        if occluded {
            self.gpu_governor.cancel_waiter(id.into());
        }
        if let Some(sec) = self.secondary_windows.get_mut(&id) {
            sec.lifecycle.set_occluded(occluded);
            if occluded {
                sec.touch_router.clear();
                sec.surface.park(self.gpu.as_ref());
                sec.ctrl_pressed = false;
                sec.shift_pressed = false;
                sec.alt_pressed = false;
                sec.super_pressed = false;
                sec.interaction_manager
                    .pause_input(&mut sec.root_widget, &sec.box_map);
                sec.hit_boxes.clear();
                sec.box_map.clear();
            }
        } else if self.window.as_ref().is_some_and(|w| w.id() == id) {
            self.set_main_occluded(occluded);
            return;
        }
        if !occluded {
            self.restore_native_surfaces();
        }
    }

    /// Headless/custom-host entry point for visibility of the primary viewport.
    pub fn set_main_occluded(&mut self, occluded: bool) {
        self.lifecycle.set_occluded(occluded);
        if occluded {
            self.touch_router.clear();
            self.surface.park(self.gpu.as_ref());
            self.ctrl_pressed = false;
            self.shift_pressed = false;
            self.alt_pressed = false;
            self.super_pressed = false;
            if let Some(root) = &mut self.root_widget {
                self.interaction_manager.pause_input(root, &self.box_map);
            }
            self.hit_boxes.clear();
            self.box_map.clear();
        } else if self.lifecycle.is_active() {
            self.redraw_invalidated = true;
            self.restore_native_surfaces();
        }
    }

    pub(super) fn restore_native_surfaces(&mut self) {
        self.restore_native_surfaces_of(None);
    }

    /// [`restore_native_surfaces`](Self::restore_native_surfaces) for one
    /// window only (`Some`), or for all of them.
    ///
    /// A resize touches the window that changed size. Every resize
    /// event of one window used to request a full frame (acquire, paint,
    /// present) of every other window, whose size had not changed: dragging
    /// the edge of a window drew all the others at the event rate.
    pub(super) fn restore_native_surfaces_of(&mut self, only: Option<WindowId>) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        let main_too = only.is_none() || only == self.main_window_id;
        if main_too && self.lifecycle.is_active() {
            // A surface coming back tries its image at once.
            self.acquire_gate.reset();
            if let Some(win) = &self.window {
                let change = restore_window(&mut self.surface, gpu, win, [self.width, self.height]);
                if let (Some(t), Some(change)) = (&self.telemetry, change) {
                    t.surface_reconfigured(change);
                }
                request_redraw(win, &self.diagnostics);
            }
        }
        for secondary in self
            .secondary_windows
            .values_mut()
            .filter(|s| s.lifecycle.is_active() && only.is_none_or(|id| id == s.id))
        {
            secondary.acquire_gate.reset();
            let size = [secondary.width, secondary.height];
            restore_window(&mut secondary.surface, gpu, &secondary.window, size);
            request_redraw(&secondary.window, &self.diagnostics);
        }
    }
}

/// Gives a window on screen a swapchain of its size; what changed, if
/// anything did.
fn restore_window(
    surface: &mut WindowSurface,
    gpu: &RenderDevice,
    window: &Arc<Window>,
    [width, height]: [u32; 2],
) -> Option<&'static str> {
    if surface.resize(gpu, width, height) {
        return Some("resize");
    }
    match surface.reopen(gpu, window) {
        Ok(made) => made.then_some("restore"),
        Err(e) => {
            log_warn!("[iron-engine-ui] Window surface resume: {e}");
            None
        }
    }
}
