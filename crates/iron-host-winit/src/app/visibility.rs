//! Visibility of the native windows: suspension, resumption, occlusion and restoration of the surfaces.

use super::*;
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
                .update_visibility(win.is_minimized(), win.is_visible());
            if active && !self.lifecycle.is_active() {
                self.save_pipeline_cache();
                // In the background the system may end the process.
                self.save_state_in_background();
                self.touch_router.clear();
                // Minimized or hidden: the app is in the background.
                self.note_phase(iron_engine_runtime::guardian::AppPhase::Background);
                park_ordered(&mut self.ordered_renderer, self.device.as_ref());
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
            sec.lifecycle
                .update_visibility(sec.window.is_minimized(), sec.window.is_visible());
            if active && !sec.lifecycle.is_active() {
                sec.touch_router.clear();
                park_ordered(&mut sec.ordered_renderer, self.device.as_ref());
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
        self.pre_acquired = None;
        self.acquire_gate.reset();
        self.surface = None;
        park_ordered(&mut self.ordered_renderer, self.device.as_ref());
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
            secondary.surface = None;
            park_ordered(&mut secondary.ordered_renderer, self.device.as_ref());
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
                .update_visibility(win.is_minimized(), win.is_visible());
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
                secondary.window.is_visible(),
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
        if occluded {
            self.gpu_governor.cancel_waiter(id.into());
        }
        if let Some(sec) = self.secondary_windows.get_mut(&id) {
            sec.lifecycle.set_occluded(occluded);
            if occluded {
                sec.touch_router.clear();
                park_ordered(&mut sec.ordered_renderer, self.device.as_ref());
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
            park_ordered(&mut self.ordered_renderer, self.device.as_ref());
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
        let (Some(instance), Some(adapter), Some(device)) =
            (&self.instance, &self.adapter, &self.device)
        else {
            return;
        };
        let main_too = only.is_none() || only == self.main_window_id;
        if main_too && self.lifecycle.is_active() {
            // A surface coming back tries its image at once.
            self.acquire_gate.reset();
            if let (Some(win), Some(config)) = (&self.window, &mut self.config) {
                if let Some(surface) = &self.surface {
                    // A window over the device's texture limit
                    // gets the surface the device can make.
                    let (width, height) =
                        super::gpu::surface_extent_for(device, self.width, self.height);
                    if config.width != width || config.height != height {
                        // A held image belongs to the old size.
                        self.pre_acquired = None;
                        config.width = width;
                        config.height = height;
                        // A failure is caught by the frame (`surface_matches`).
                        let _ = super::surface_config::configure_surface(device, surface, config);
                        if let Some(t) = &self.telemetry {
                            t.surface_reconfigured("resize");
                        }
                    }
                }
                if self.surface.is_none() {
                    match restore_surface(instance, adapter, device, win, config) {
                        Ok(surface) => {
                            self.pre_acquired = None;
                            self.surface = Some(surface);
                            if let Some(t) = &self.telemetry {
                                t.surface_reconfigured("restore");
                            }
                        }
                        Err(e) => {
                            log_warn!("[iron-engine-ui] Main surface resume: {e}")
                        }
                    }
                }
                request_redraw(win, &self.diagnostics);
            }
        }
        for secondary in self
            .secondary_windows
            .values_mut()
            .filter(|s| s.lifecycle.is_active() && only.is_none_or(|id| id == s.id))
        {
            // A surface coming back tries its image at once.
            secondary.acquire_gate.reset();
            if let Some(surface) = &secondary.surface {
                let (width, height) =
                    super::gpu::surface_extent_for(device, secondary.width, secondary.height);
                if secondary.config.width != width || secondary.config.height != height {
                    secondary.config.width = width;
                    secondary.config.height = height;
                    let _ = super::surface_config::configure_surface(
                        device,
                        surface,
                        &secondary.config,
                    );
                }
            }
            if secondary.surface.is_none() {
                match restore_surface(
                    instance,
                    adapter,
                    device,
                    &secondary.window,
                    &mut secondary.config,
                ) {
                    Ok(surface) => secondary.surface = Some(surface),
                    Err(e) => log_warn!("[iron-engine-ui] Secondary surface resume: {e}"),
                }
            }
            request_redraw(&secondary.window, &self.diagnostics);
        }
    }
}

/// A window going hidden (minimized, occluded, zero size, Android in
/// the background or recreating its surface on rotation) keeps its ordered
/// executor's compiled pipelines and gives back the window-sized targets
/// (`OrderedRenderer::park`); coming back only recreates the targets.
/// Without a device, or if the targets cannot shrink, the executor is dropped.
pub(super) fn park_ordered(
    renderer: &mut Option<iron_gpu_wgpu::OrderedRenderer>,
    device: Option<&wgpu::Device>,
) {
    let parked = match (renderer.as_mut(), device) {
        (Some(r), Some(d)) => r.park(d),
        (None, _) => true,
        _ => false,
    };
    if !parked {
        *renderer = None;
    }
}
