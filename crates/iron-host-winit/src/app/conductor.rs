//! Glue of the MainConductor, loop-wake notifiers and the host's `MainContext` contract.

use super::*;

/// Arms one external timer for the next UI timer: `Some(delay)` (re)arms
/// it, `None` clears it. The web host installs one that keeps a single
/// `setTimeout` (one JS closure created once) whose callback wakes the
/// `MainHandle`; see [`WinitApp::with_timer_arm`].
pub type TimerArm = Box<dyn FnMut(Option<std::time::Duration>)>;

impl WinitApp {
    /// Routes the UI timer deadline (`MainHandle::run_after`, `interval`) to
    /// `arm` instead of folding it into winit's `ControlFlow::WaitUntil`.
    /// The host calls it after every loop iteration with the time until the
    /// earliest timer (`None` when there is none); the callback must wake
    /// the `MainHandle` when it expires, and should skip re-arming for an
    /// unchanged deadline.
    pub fn with_timer_arm(mut self, arm: TimerArm) -> Self {
        self.timer_arm = Some(arm);
        if let Some(telemetry) = &self.telemetry {
            telemetry.set_timer_wake_source(self.timer_wake_source());
        }
        self
    }

    /// When the loop must wake for the earliest UI timer: `None` keeps the
    /// host in `ControlFlow::Wait` (no timer, or an installed
    /// [`TimerArm`] owns the wake-up). A deadline too far to represent
    /// counts as none.
    pub(super) fn timer_deadline(&mut self, now: crate::HostInstant) -> Option<crate::HostInstant> {
        // Drain contract: the deadline comes from the last drain's report;
        // only a timer scheduled or dropped after it (outside a drain) makes
        // the host ask the queue again.
        let next = if self.conductor.timers_changed_since_drain() {
            self.conductor.next_deadline()
        } else {
            self.drained_timer_deadline
        };
        let delay = next.map(|at| at.saturating_sub(self.conductor.now()));
        if let Some(arm) = &mut self.timer_arm {
            arm(delay);
            return None;
        }
        delay.and_then(|delay| now.checked_add(delay))
    }
}

/// Moves the operating system cursor to a point of the main window (logical
/// dp, window coordinates) from any thread. The window then receives real
/// `CursorMoved` events, which makes it the tool of idle probes that measure
/// "mouse moving over content that does not react".
/// Returns `false` when the UI mailbox is full or closed.
pub fn post_cursor_move(handle: &MainHandle, x: f64, y: f64) -> bool {
    handle
        .post_with(
            Priority::Urgent,
            host_job(move |app| {
                if let Some(window) = &app.window {
                    let _ = window.set_cursor_position(winit::dpi::LogicalPosition::new(x, y));
                }
            }),
        )
        .is_ok()
}

/// Wraps work that needs the concrete host (the page host, the
/// native accessibility adapter). The job is skipped
/// if the context is not a `WinitApp`.
pub fn host_job(
    f: impl FnOnce(&mut WinitApp) + Send + 'static,
) -> impl FnOnce(&mut (dyn MainContext + 'static)) + Send + 'static {
    move |ctx: &mut (dyn MainContext + 'static)| {
        let any: &mut dyn std::any::Any = ctx;
        if let Some(app) = any.downcast_mut::<WinitApp>() {
            f(app);
        }
    }
}

impl MainContext for WinitApp {
    /// Queued for the next turn of the event loop, where the window
    /// can be created. The web page and phones have one surface: refused.
    fn open_window(
        &mut self,
        request: iron_engine_core::core::conductor::WindowRequest,
    ) -> Result<(), iron_engine_core::core::conductor::WindowRequest> {
        // One surface on the web page and on phones: asked of the single
        // place that knows the platform, as the GPU backend choice does.
        if matches!(
            iron_platform_detect::detect_family(),
            crate::platform::OsFamily::Web
                | crate::platform::OsFamily::Android
                | crate::platform::OsFamily::Ios
        ) {
            return Err(request);
        }
        self.window_open_requests.push(request);
        Ok(())
    }
    fn request_redraw(&mut self) {
        self.drain_redraw_all = true;
        if !self.conductor.is_draining() {
            self.redraw_invalidated = true;
            if let Some(win) = &self.window {
                request_redraw(win.as_ref(), &self.diagnostics);
            }
            for sec in self.secondary_windows.values() {
                request_redraw(&sec.window, &self.diagnostics);
            }
            self.drain_redraw_all = false;
        }
    }
    fn request_layout(&mut self) {
        // A dirty engine refuses to reuse the last frame, so the next frame
        // runs the root's `layout` (clean retained children recall their
        // nodes) and solves once.
        self.layout_engine.mark_dirty();
        for sec in self.secondary_windows.values_mut() {
            sec.layout_engine.mark_dirty();
        }
        MainContext::request_redraw(self);
    }
    fn request_window_redraw(&mut self, window: HostWindowId) {
        let window = native_id(window);
        let target = (self.main_window_id != Some(window)).then_some(window);
        if self.conductor.is_draining() {
            self.wake_window(target);
        } else if let Some(win) = self.window.as_ref().filter(|w| w.id() == window) {
            request_redraw(win.as_ref(), &self.diagnostics);
        } else if let Some(sec) = self.secondary_windows.get(&window) {
            request_redraw(&sec.window, &self.diagnostics);
        }
    }
    fn window_ids(&self) -> Vec<HostWindowId> {
        self.main_window_id
            .into_iter()
            .chain(self.secondary_windows.keys().copied())
            .map(host_id)
            .collect()
    }
    fn request_exit(&mut self) {
        WinitApp::request_exit(self);
    }
    fn exit_requested(&self) -> bool {
        self.exit_requested
    }
    fn window_geometry(&self) -> Option<[i32; 4]> {
        let window = self.window.as_ref()?;
        let position = window.outer_position().ok()?;
        let size = window.inner_size();
        Some([
            position.x,
            position.y,
            i32::try_from(size.width).ok()?,
            i32::try_from(size.height).ok()?,
        ])
    }
    fn focus_path(&self) -> Option<usize> {
        self.interaction_manager.focus_path(&self.hit_boxes)
    }
    fn theme(&self) -> &ThemeManager {
        &self.theme_manager
    }
    fn set_ui_metrics(&mut self, metrics: iron_engine_core::core::metrics::UiMetrics) -> bool {
        if !self.conductor.is_draining() {
            return WinitApp::set_ui_metrics(self, metrics);
        }
        if self.theme_manager.ui_metrics() == metrics {
            return false;
        }
        self.theme_manager.set_ui_metrics(metrics);
        self.redraw_invalidated = true;
        // One redraw per window when the drain ends.
        self.telemetry_theme();
        self.drain_redraw_all = true;
        true
    }
    fn set_font_settings(&mut self, settings: iron_engine_core::core::theme::FontSettings) -> bool {
        if !self.theme_manager.set_font_settings(settings) {
            return false;
        }
        self.theme_changed_by_job();
        true
    }
    fn set_dark_mode(&mut self, dark: bool) -> bool {
        if self.theme_manager.config().dark == dark {
            return false;
        }
        self.theme_manager.set_dark_mode(dark);
        self.theme_changed_by_job();
        true
    }
    fn set_contrast(&mut self, contrast: md3_design::color::ContrastLevel) -> bool {
        if self.theme_manager.config().contrast == contrast {
            return false;
        }
        self.theme_manager.set_contrast(contrast);
        self.theme_changed_by_job();
        true
    }
    fn set_seed_variant(
        &mut self,
        seed: md3_design::color::Argb,
        variant: md3_design::color::Variant,
    ) -> bool {
        let current = self.theme_manager.config();
        if current.seed == seed && current.variant == variant {
            return false;
        }
        let config = current.clone().with_seed(seed).with_variant(variant);
        let _ = self.theme_manager.set_config(config);
        self.theme_changed_by_job();
        true
    }
    fn set_reduced_motion(&mut self, reduced: bool) -> bool {
        if self.theme_manager.config().reduced_motion == reduced {
            return false;
        }
        self.theme_manager.set_reduced_motion(reduced);
        self.theme_changed_by_job();
        true
    }
    fn set_motion_policy(&mut self, policy: md3_design::MotionPolicy) -> bool {
        if self.theme_manager.motion_policy() == policy {
            return false;
        }
        self.theme_manager.set_motion_policy(policy);
        self.theme_changed_by_job();
        true
    }
    fn set_motion_spec(&mut self, spec: md3_design::motion::MotionSpec) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_motion_spec(spec);
        if self.theme_manager.revision() == before {
            return false;
        }
        self.theme_changed_by_job();
        true
    }
    fn set_color(
        &mut self,
        role: md3_design::ColorRole,
        color: Option<md3_design::color::Argb>,
    ) -> bool {
        let (pins, revision) = (self.theme_manager.colors(), self.theme_manager.revision());
        self.theme_manager.set_color(role, color);
        if self.theme_manager.colors() == pins {
            return false;
        }
        // A pin that is not applied (high contrast) changes no pixel.
        if self.theme_manager.revision() != revision {
            self.theme_changed_by_job();
        }
        true
    }
    fn set_token(&mut self, name: &'static str, value: Option<md3_design::TokenValue>) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_token(name, value);
        if self.theme_manager.revision() == before {
            return false;
        }
        self.theme_changed_by_job();
        true
    }
    fn set_interaction_effects(&mut self, effects: md3_design::InteractionEffects) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_interaction_effects(effects);
        if self.theme_manager.revision() == before {
            return false;
        }
        self.theme_changed_by_job();
        true
    }
    fn set_profile(&mut self, profile: &md3_design::VisualProfile) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_profile(profile);
        let changed = self.theme_manager.revision() != before;
        if changed {
            self.theme_changed_by_job();
        }
        changed
    }
    fn set_scroll_edges(&mut self, depth: f32) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_scroll_edges(depth);
        let changed = self.theme_manager.revision() != before;
        if changed {
            self.theme_changed_by_job();
        }
        changed
    }
    fn set_glass_intensity(&mut self, intensity: f32) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_glass_intensity(intensity);
        let changed = self.theme_manager.revision() != before;
        if changed {
            self.theme_changed_by_job();
        }
        changed
    }
    fn set_light_from_motion(&mut self, enabled: bool) -> bool {
        self.set_light_motion(enabled, crate::platform::shared())
    }
    fn set_content_under_system_bars(&mut self, under: bool) -> bool {
        if self.layout_engine.covers_safe_area() == under {
            return false;
        }
        self.layout_engine.set_covers_safe_area(under);
        self.theme_changed_by_job();
        true
    }
    fn set_reduced_motion_policy(&mut self, policy: md3_design::motion::ReducedMotion) -> bool {
        if self.theme_manager.reduced_motion_policy() == policy {
            return false;
        }
        self.theme_manager.set_reduced_motion_policy(policy);
        self.theme_changed_by_job();
        true
    }
    fn set_text_direction(
        &mut self,
        direction: iron_engine_core::core::theme::TextDirection,
    ) -> bool {
        if self.theme_manager.text_direction() == direction {
            return false;
        }
        self.theme_manager.set_text_direction(direction);
        self.theme_changed_by_job();
        true
    }
    fn set_surface_group(
        &mut self,
        group: iron_engine_core::core::theme::SurfaceGroup,
        patch: iron_engine_core::core::theme::SurfacePatch,
    ) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_surface_group(group, patch);
        let changed = self.theme_manager.revision() != before;
        if changed {
            self.theme_changed_by_job();
        }
        changed
    }
    fn set_slot_style(
        &mut self,
        slot: iron_engine_core::core::theme::StyleSlot,
        patch: iron_engine_core::core::theme::SlotPatch,
    ) -> bool {
        let before = self.theme_manager.revision();
        self.theme_manager.set_slot_style(slot, patch);
        let changed = self.theme_manager.revision() != before;
        if changed {
            self.theme_changed_by_job();
        }
        changed
    }
    fn set_locale_tag(&mut self, tag: &'static str) -> bool {
        if self.theme_manager.locale_tag() == tag {
            return false;
        }
        self.theme_manager.set_locale_tag(tag);
        self.theme_changed_by_job();
        true
    }
    fn main_handle(&self) -> MainHandle {
        self.main_handle.clone()
    }
    fn set_window_title(&mut self, title: &str) {
        WinitApp::set_title(self, title);
    }
    fn window_title(&self) -> &str {
        &self.title
    }
    fn set_fullscreen(&mut self, fullscreen: bool) {
        WinitApp::set_fullscreen(self, fullscreen);
    }
    fn is_fullscreen(&self) -> bool {
        WinitApp::is_fullscreen(self)
    }
    fn set_capture_protection(&mut self, protected: bool) -> bool {
        self.native_window_handle().is_some_and(|window| {
            crate::platform::shared()
                .window
                .set_capture_protection(window, protected)
                .is_ok()
        })
    }
    fn request_attention(&mut self) -> bool {
        self.native_window_handle().is_some_and(|window| {
            crate::platform::shared()
                .window
                .request_attention(window)
                .is_ok()
        })
    }
    fn main_window_handle(&self) -> Option<isize> {
        self.native_window_handle()
    }
    fn system_back(&mut self) -> bool {
        WinitApp::system_back(self)
    }
    fn system_back_progress(&mut self, progress: f32) -> bool {
        WinitApp::system_back_progress(self, progress)
    }
    fn system_back_cancel(&mut self) -> bool {
        WinitApp::system_back_cancel(self)
    }
}

impl WinitApp {
    /// A job changed the theme: everything is painted again, once per window
    /// (at the end of the drain, or right away outside one).
    pub(super) fn theme_changed_by_job(&mut self) {
        self.redraw_invalidated = true;
        self.telemetry_theme();
        if self.conductor.is_draining() {
            self.drain_redraw_all = true;
        } else {
            for window in self
                .window
                .iter()
                .chain(self.secondary_windows.values().map(|s| &s.window))
            {
                request_redraw(window, &self.diagnostics);
            }
        }
    }

    /// Ends the event loop at the next idle point, as closing the main window
    /// would. Safe to call from a job posted through `main_handle`.
    pub fn request_exit(&mut self) {
        // `about_to_wait` follows every event and reads this at its end.
        self.exit_requested = true;
    }

    /// Whether an exit has been requested.
    pub fn exit_requested(&self) -> bool {
        self.exit_requested
    }

    /// `Clone + Send + Sync` handle of this host's `MainConductor`.
    /// Jobs posted through it run on the UI thread during the next drain and
    /// receive `&mut dyn MainContext`.
    pub fn main_handle(&self) -> MainHandle {
        self.main_handle.clone()
    }

    /// Callback run (from any thread) when work arrives for the UI thread;
    /// coalesced: one call per batch, not per job. `run()` installs one that
    /// sends a winit user event; tests may install their own.
    pub fn set_main_wake_notifier<F: Fn() + Send + Sync + 'static>(&self, f: F) {
        self.conductor.set_wake_notifier(Arc::new(f));
    }

    /// The main job running now belongs to test instrumentation (the
    /// MCP server): the frame that follows is not reported as caused by a
    /// job because of it. Call it from inside the job.
    pub fn note_instrumentation_job(&mut self) {
        self.instrumentation_jobs = self.instrumentation_jobs.wrapping_add(1);
    }

    /// The main job running now read state and changed nothing: the
    /// drain it belongs to asks for no redraw and no tick because of it.
    /// Call it from inside the job.
    pub fn note_inert_job(&mut self) {
        self.inert_jobs = self.inert_jobs.wrapping_add(1);
    }

    /// Takes the keyboard focus from the widget that has it (it gets
    /// its blur), for a deliberate rebuild of what is on screen: the rebuilt
    /// widgets are new ones and no focus is "lost".
    pub fn clear_keyboard_focus(&mut self) {
        if let Some(root) = &mut self.root_widget {
            self.interaction_manager
                .set_keyboard_focus(None, root, &self.box_map);
        }
    }

    /// An action injected for the user (MCP `click`, `press_keys`,
    /// `wheel`, `type`) starts now: the next frame records its latency, as a
    /// real press does. `kind` is `click`, `key`, `scroll` or `touch`.
    pub fn observe_injected_action(&self, kind: &'static str) {
        self.observe_action(kind, iron_engine_runtime::observe::now_ms(), false);
    }

    /// Runs pending UI-thread jobs, including the ones they post, within the
    /// drain budget (`max_tasks_per_cycle` jobs, 2 ms). Afterwards each
    /// window that something asked to redraw gets exactly one redraw
    /// request. Returns the number of jobs run. A nested call (from inside a
    /// job) does nothing and returns 0.
    pub fn drain_pending_tasks(&mut self) -> usize {
        if self.conductor.is_draining() {
            return 0;
        }
        let budget = DrainBudget {
            max_jobs: self.max_tasks_per_cycle.max(1),
            ..DrainBudget::default()
        };
        // Tests count jobs, not time: on a loaded machine (the workspace
        // suite in parallel) the first job alone can spend the 2 ms budget,
        // leaving the wake it posted for a later drain. The time cap itself
        // is covered by iron-conductor's own tests.
        #[cfg(test)]
        let budget = DrainBudget {
            max_time: std::time::Duration::from_secs(5),
            ..budget
        };
        let conductor = self.conductor.clone();
        let drain_started = iron_engine_runtime::observe::now_ms();
        let instrumentation = self.instrumentation_jobs;
        let inert = self.inert_jobs;
        let report = conductor.drain_until_idle(self, budget);
        self.observe_drain(drain_started, report.ran, report.remaining);
        // Jobs of the test instrumentation (an MCP request, its
        // per-frame poll) are not work of the app. A drain that ran
        // only those wakes no frame of the app: their post sites and the
        // redraws they ask for name no rest owner, and the frame is marked
        // as the instrumentation's.
        let own = self.instrumentation_jobs.wrapping_sub(instrumentation);
        let instrumentation_only = report.ran as u64 <= own;
        // The posted jobs just run name the next frame's waker.
        let origins = conductor.take_job_origins();
        if !instrumentation_only {
            for origin in origins {
                iron_engine_core::core::dirty::note_wake_site("job", origin);
            }
        }
        self.drained_timer_deadline = report.next_deadline;
        // A job that only read counters (`inspect_idle`) leaves the
        // windows as they are: no redraw, no tick.
        if report.ran as u64 > self.inert_jobs.wrapping_sub(inert) {
            self.redraw_invalidated = true;
            // A frame the instrumentation alone preceded keeps its own cause
            // (input, animation...).
            if instrumentation_only {
                if let Some(t) = &self.telemetry {
                    t.note_instrumentation_frame();
                }
            } else {
                self.telemetry_cause(iron_engine_core::core::telemetry::FrameCause::Job);
            }
            // A job (a signal write, a wake, a posted change) may have started an animation.
            // From rest the next host step ticks at once; while animating it
            // waits for the refresh like any other visit (frame pacing).
            self.request_tick_all();
        }
        // Redraws owed by wakes that could not be posted (mailbox full).
        let owed = std::mem::take(&mut *self.wake_owed.lock().unwrap_or_else(|e| e.into_inner()));
        for target in owed {
            self.wake_window(target);
        }
        let targets = std::mem::take(&mut self.drain_targets);
        if std::mem::take(&mut self.drain_rebind) {
            self.invalidate_wake_bindings();
        }
        if std::mem::take(&mut self.drain_redraw_all) {
            #[cfg(test)]
            self.redraw_log.push((true, None));
            if let Some(win) = &self.window {
                request_frame(
                    !instrumentation_only,
                    win,
                    &mut self.surface,
                    self.modal_loop,
                    &self.diagnostics,
                );
            }
            for sec in self.secondary_windows.values_mut() {
                request_frame(
                    !instrumentation_only,
                    &sec.window,
                    &mut sec.surface,
                    self.modal_loop,
                    &self.diagnostics,
                );
            }
        } else {
            // Widget wakes redraw only their own window.
            for target in targets {
                #[cfg(test)]
                self.redraw_log.push((false, target));
                match target {
                    Some(id) => {
                        if let Some(sec) = self.secondary_windows.get_mut(&id) {
                            request_frame(
                                !instrumentation_only,
                                &sec.window,
                                &mut sec.surface,
                                self.modal_loop,
                                &self.diagnostics,
                            );
                        }
                    }
                    None => {
                        if let Some(win) = &self.window {
                            request_frame(
                                !instrumentation_only,
                                win,
                                &mut self.surface,
                                self.modal_loop,
                                &self.diagnostics,
                            );
                        }
                    }
                }
            }
        }
        report.ran
    }

    /// A job changed state the host cannot see (native accessibility
    /// action): redraw every window and rebind wakes when the drain ends.
    #[cfg(any(native_adapter, test))]
    pub(crate) fn after_external_change(&mut self) {
        self.drain_redraw_all = true;
        self.drain_rebind = true;
    }

    /// Run from a widget wake: redraw the window owning that tree only, once
    /// per drain.
    pub(super) fn wake_window(&mut self, target: Option<WindowId>) {
        // A wake means something changed outside the widget tree (a
        // controller, a service, another thread) that marked nothing in it.
        // The idle and clean records of the containers are keyed by the mark
        // counter: advancing it here, in the one place every widget wake
        // passes, makes the tick pass ask the widgets again instead of
        // answering from a record taken before the change. A widget no
        // longer has to remember it.
        iron_engine_core::core::dirty::OutsideMarks::of_this_thread().mark();
        if !self.drain_targets.contains(&target) {
            self.drain_targets.push(target);
        }
    }

    /// Stable per-tree notifier. Coalesced: while one wake job for this tree
    /// is queued, further signal writes post nothing.
    pub(super) fn wake_notifier(
        handle: MainHandle,
        target: Option<WindowId>,
        owed: Arc<std::sync::Mutex<Vec<Option<WindowId>>>>,
    ) -> WakeNotifier {
        let queued = Arc::new(std::sync::atomic::AtomicBool::new(false));
        Arc::new(move || {
            if queued.swap(true, std::sync::atomic::Ordering::AcqRel) {
                return;
            }
            let flag = queued.clone();
            let posted = handle.post(host_job(move |app| {
                flag.store(false, std::sync::atomic::Ordering::Release);
                app.wake_window(target);
            }));
            if posted.is_err() {
                queued.store(false, std::sync::atomic::Ordering::Release);
                // Mailbox full: the redraw is owed, not lost. The next drain
                // applies it; wake the host so one runs.
                {
                    let mut owed = owed.lock().unwrap_or_else(|e| e.into_inner());
                    if !owed.contains(&target) {
                        owed.push(target);
                    }
                }
                handle.wake();
            }
        })
    }

    /// Forget which trees hold the wake notifier; the next host step rebinds.
    pub(super) fn invalidate_wake_bindings(&mut self) {
        self.main_wake_bound = false;
        for sec in self.secondary_windows.values_mut() {
            sec.wake_bound = false;
        }
    }

    /// Bind each tree's stable notifier once: at mount, after a structural
    /// change (new widget ids in layout, root replacement, untargeted task),
    /// never per iteration. Containers that mount children later
    /// (DynamicView, carousel, workspace) forward the notifier they hold.
    pub(super) fn bind_wakeups(&mut self) -> bool {
        let mut rebound = false;
        if !self.main_wake_bound {
            if let Some(root) = &mut self.root_widget {
                let sender = self.main_handle.clone();
                let owed = self.wake_owed.clone();
                let wake = self
                    .main_wake
                    .get_or_insert_with(|| Self::wake_notifier(sender, None, owed))
                    .clone();
                root.set_wakeup_notifier(wake);
                if let Some(d) = &self.diagnostics {
                    d.wake_bound();
                }
                self.main_wake_bound = true;
                rebound = true;
            }
        }
        for (id, sec) in self.secondary_windows.iter_mut() {
            if sec.wake_bound {
                continue;
            }
            let sender = self.main_handle.clone();
            let owed = self.wake_owed.clone();
            let id = *id;
            let wake = sec
                .wake
                .get_or_insert_with(|| Self::wake_notifier(sender, Some(id), owed))
                .clone();
            sec.root_widget.set_wakeup_notifier(wake);
            if let Some(d) = &self.diagnostics {
                d.wake_bound();
            }
            sec.wake_bound = true;
            rebound = true;
        }
        rebound
    }
}

/// What a close request of the main window came to
/// ([`WinitApp::request_close`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainCloseOutcome {
    /// Nothing held it: the app exits at the next idle point.
    Closing,
    /// The close handler answered `Cancel` (it may show a confirmation).
    Vetoed,
    /// A detached panel cannot close yet; the window stays.
    PanelsKeptOpen,
}

/// Main window control.
impl WinitApp {
    /// Start the main window maximized. Applies to the window created after the call.
    /// No effect on web: the canvas follows the page CSS.
    pub fn with_maximized(mut self, maximized: bool) -> Self {
        self.start_maximized = maximized;
        self
    }

    /// Minimum inner size of the main window, in logical pixels.
    /// No effect on web: size the canvas container with CSS instead.
    pub fn with_min_size(mut self, width: u32, height: u32) -> Self {
        self.min_size = Some((width, height));
        self
    }

    /// Handler asked when the user closes the main window (button, Alt+F4).
    /// It may open a confirmation and answer `Cancel`; `request_exit` is never vetoed.
    /// Never called on web: the browser closes the tab without a `CloseRequested` event.
    pub fn with_on_close_requested(
        mut self,
        handler: impl FnMut(&mut WinitApp) -> iron_engine_core::core::conductor::CloseDecision + 'static,
    ) -> Self {
        self.close_handler = Some(Box::new(handler));
        self
    }

    /// Old name of [`with_on_close_requested`](Self::with_on_close_requested).
    #[deprecated(since = "0.2.1", note = "use `with_on_close_requested`")]
    pub fn on_close_requested(
        self,
        handler: impl FnMut(&mut WinitApp) -> iron_engine_core::core::conductor::CloseDecision + 'static,
    ) -> Self {
        self.with_on_close_requested(handler)
    }

    /// Closes the main window the way its close button (or Alt+F4) does:
    /// the [`with_on_close_requested`](Self::with_on_close_requested) handler
    /// decides first, then the detached panels that cannot close yet; when
    /// both let it go, the telemetry ends, the state is saved and the app
    /// exits at the next idle point ([`request_exit`](Self::request_exit)).
    /// The one path of the system's close request and of automation (the
    /// MCP `lifecycle` tool, action `close`).
    pub fn request_close(&mut self) -> MainCloseOutcome {
        if self.close_vetoed() {
            // The handler may have opened a confirmation dialog.
            self.redraw_main();
            return MainCloseOutcome::Vetoed;
        }
        if !self.approve_native_shutdown() {
            self.redraw_main();
            return MainCloseOutcome::PanelsKeptOpen;
        }
        self.telemetry_finish("window_closed");
        // The final save, before the process can end.
        self.save_state_now();
        self.request_exit();
        MainCloseOutcome::Closing
    }

    /// Runs the close handler; `true` when it vetoed the close.
    pub(super) fn close_vetoed(&mut self) -> bool {
        let Some(mut handler) = self.close_handler.take() else {
            return false;
        };
        let decision = handler(self);
        if self.close_handler.is_none() {
            self.close_handler = Some(handler);
        }
        decision == iron_engine_core::core::conductor::CloseDecision::Cancel
    }

    /// Title of the main window; on web winit writes it to `document.title`.
    pub fn set_title(&mut self, title: &str) {
        if self.title == title {
            return;
        }
        title.clone_into(&mut self.title);
        if let Some(window) = &self.window {
            window.set_title(title);
        }
    }

    /// Returns the window title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Borderless full screen of the main window (F11 is left to the application).
    /// On web winit asks the browser via `requestFullscreen`, which only succeeds
    /// inside a user gesture; [`is_fullscreen`](Self::is_fullscreen) reports the real state.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
        if let Some(window) = &self.window {
            window
                .set_fullscreen(fullscreen.then_some(winit::window::Fullscreen::Borderless(None)));
        }
    }

    /// Real full-screen state when the window exists (the user or the browser may leave
    /// full screen on their own), else the requested one.
    pub fn is_fullscreen(&self) -> bool {
        self.window
            .as_ref()
            .map_or(self.fullscreen, |window| window.fullscreen().is_some())
    }
}
