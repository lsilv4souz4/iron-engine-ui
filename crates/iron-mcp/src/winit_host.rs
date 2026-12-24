//! The MCP server on a `WinitApp` (feature `winit`, on by default):
//! the host trait for the window host and [`install`].

use crate::json::Json;
use crate::runtime::{attach, stash_file, McpAttachment};
use crate::server::{
    AppHooks, BackGesture, EnvironmentChange, FileInput, KeyModifiers, LifecycleEvent,
    McpCaptureError, McpConfig, McpHost, PointerButton, PointerInput, SystemChange, TouchPhase,
};
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::conductor::MainContext;
use iron_host_winit::WinitApp;

impl McpHost for WinitApp {
    fn note_instrumentation_job(&mut self) {
        WinitApp::note_instrumentation_job(self);
    }
    fn note_inert_job(&mut self) {
        WinitApp::note_inert_job(self);
    }
    fn scene_samples(&self) -> Option<iron_engine_core::inspector::SceneSamples> {
        Some(self.frame_scene_samples())
    }
    // What the server does for the user is an action of the user:
    // each of these starts the action clock of the observer, so the next
    // frame records its latency as a real press does.
    fn dispatch_action(&mut self, action: &SemanticAction) -> bool {
        self.observe_injected_action("click");
        injected("action", || self.dispatch_semantic_action(action))
    }
    fn inject_key(&mut self, key_code: u32, ctrl: bool) -> bool {
        self.observe_injected_action("key");
        injected("key", || WinitApp::inject_key(self, key_code, ctrl))
    }
    fn inject_text(&mut self, text: String) -> bool {
        self.observe_injected_action("key");
        injected("text", || self.inject_text_commit(text))
    }
    fn inject_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        self.observe_injected_action("scroll");
        injected("wheel", || {
            WinitApp::inject_wheel(
                self,
                iron_engine_core::core::coords::LogicalPoint::new(x, y),
                0.0,
                dy,
            )
        })
    }
    fn request_frame(&mut self) {
        MainContext::request_redraw(self);
    }
    fn request_next_frame(&mut self) {
        self.request_paced_frame();
    }
    fn theme_json(&self) -> Json {
        let theme = self.theme_manager();
        // Where a change of colors is going, not each step of it.
        let roles = md3_design::scheme_color_roles(theme.target_scheme())
            .iter()
            .map(|(name, color)| ((*name).to_owned(), Json::String(color.to_hex())))
            .collect();
        Json::object([
            ("dark", Json::Bool(theme.is_dark())),
            ("seed", Json::String(theme.seed_color().to_hex())),
            ("locale", Json::str(theme.locale_tag())),
            ("profile", Json::str(theme.profile().kind().name())),
            (
                "facets",
                Json::object(
                    md3_design::Facet::ALL
                        .map(|facet| (facet.name(), Json::str(theme.profile().get(facet).name()))),
                ),
            ),
            ("colors", Json::Object(roles)),
        ])
    }
    fn note_inert_request(&mut self) {
        self.note_inert_job();
    }
    fn clear_focus(&mut self) {
        self.clear_keyboard_focus();
    }
    fn telemetry_reset(&mut self) -> bool {
        self.telemetry()
            .map(iron_engine_core::core::telemetry::TelemetryRecorder::reset_measurements)
            .is_some()
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        let window = self
            .native_window_handle()
            .ok_or(McpCaptureError::WindowCaptureUnavailable)?;
        iron_platform_detect::shared()
            .window
            .capture_window(window)
            .map_err(McpCaptureError::failed)
    }
    fn telemetry_json(&self) -> Option<String> {
        self.telemetry().map(|t| t.to_json_compact(None))
    }
    fn telemetry_recorder(&self) -> Option<&iron_engine_core::core::telemetry::TelemetryRecorder> {
        self.telemetry()
    }
    fn rest_owners(&self) -> Option<Vec<(&'static str, u64, u64)>> {
        self.telemetry()
            .map(iron_engine_core::core::telemetry::TelemetryRecorder::rest_owner_totals)
    }
    fn frame_counters(&self) -> Option<iron_engine_core::core::diagnostics::FrameCounters> {
        self.ui_diagnostics()
            .map(iron_engine_core::core::diagnostics::UiDiagnostics::frame_counters)
    }
    fn inject_pointer(&mut self, input: PointerInput, x: f32, y: f32) -> bool {
        let at = iron_engine_core::core::coords::LogicalPoint::new(x, y);
        match input {
            PointerInput::Move => {
                self.pointer_moved(at);
                MainContext::request_redraw(self);
                true
            }
            PointerInput::Press | PointerInput::Release => {
                if input == PointerInput::Press {
                    self.observe_injected_action("click");
                }
                self.pointer_moved(at);
                let press = input == PointerInput::Press;
                let detail = if press { "press" } else { "release" };
                let response = injected(detail, || self.pointer_button(press, 0));
                MainContext::request_redraw(self);
                response != iron_engine_core::core::widget::EventResponse::Ignored
            }
        }
    }
    fn set_environment(&mut self, change: &EnvironmentChange) -> Result<String, String> {
        use iron_engine_core::core::theme::TextDirection;
        let mut done = Vec::new();
        if let Some(dark) = change.dark {
            self.set_dark_mode(dark);
            done.push(format!("dark={dark}"));
        }
        if let Some(tag) = change.locale {
            self.set_locale_tag(tag);
            done.push(format!("locale={tag}"));
        }
        if let Some(rtl) = change.rtl {
            self.set_text_direction(if rtl {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            });
            done.push(format!("rtl={rtl}"));
        }
        if let Some(reduced) = change.reduced_motion {
            self.set_reduced_motion(reduced);
            done.push(format!("reduced_motion={reduced}"));
        }
        if change.profile.is_some() || !change.facets.is_empty() {
            let mut profile = match change.profile.and_then(md3_design::ProfileKind::profile) {
                Some(profile) => profile,
                None => md3_design::VisualProfile::from_config(self.theme_manager().config()),
            };
            for (facet, kind) in &change.facets {
                if let Some(from) = kind.profile() {
                    profile = profile.with_facet_from(*facet, &from);
                }
            }
            self.set_profile(&profile);
            done.push(format!("profile={}", profile.kind().name()));
        }
        Ok(done.join(", "))
    }
    fn resize_window(&mut self, width: f32, height: f32) -> bool {
        self.request_window_size(width, height)
    }
    fn scale_factor(&self) -> f32 {
        WinitApp::scale_factor(self)
    }
    fn draws_frames(&self) -> bool {
        // With the GPU exhausted no frame comes until "Try again".
        self.native_lifecycle().is_active()
            && self.gpu_recovery_snapshot().status != iron_host_winit::GpuRecoveryStatus::Exhausted
    }
    fn inject_pointer_button(
        &mut self,
        input: PointerInput,
        button: PointerButton,
        x: f32,
        y: f32,
    ) -> bool {
        let code = match button {
            PointerButton::Primary => 0,
            PointerButton::Middle => 1,
            PointerButton::Secondary => 2,
        };
        let at = iron_engine_core::core::coords::LogicalPoint::new(x, y);
        let took = match input {
            PointerInput::Move => {
                self.pointer_moved(at);
                true
            }
            PointerInput::Press | PointerInput::Release => {
                let press = input == PointerInput::Press;
                if press {
                    self.observe_injected_action("click");
                    // The system cursor does not enter the press.
                    self.hold_pointer_for_automation(true);
                }
                self.pointer_moved(at);
                let detail = if press { "press" } else { "release" };
                let took = injected(detail, || self.pointer_button(press, code))
                    != iron_engine_core::core::widget::EventResponse::Ignored;
                if !press {
                    self.hold_pointer_for_automation(false);
                }
                took
            }
        };
        MainContext::request_redraw(self);
        took
    }
    fn inject_key_with(&mut self, key_code: u32, mods: KeyModifiers) -> bool {
        self.observe_injected_action("key");
        injected("key", || {
            WinitApp::inject_key_with(self, key_code, mods.shift, mods.ctrl, mods.alt)
        })
    }
    fn inject_wheel_xy(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        self.observe_injected_action("scroll");
        injected("wheel", || {
            WinitApp::inject_wheel(
                self,
                iron_engine_core::core::coords::LogicalPoint::new(x, y),
                dx,
                dy,
            )
        })
    }
    fn inject_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) -> bool {
        self.inject_ime_preedit(text, cursor)
    }
    fn inject_touch(&mut self, finger: u64, phase: TouchPhase, x: f32, y: f32) -> bool {
        use iron_engine_core::js::events::GesturePhase as G;
        let phase = match phase {
            TouchPhase::Down => G::Started,
            TouchPhase::Move => G::Moved,
            TouchPhase::Up => G::Ended,
            TouchPhase::Cancel => G::Cancelled,
        };
        let at = iron_engine_core::core::coords::LogicalPoint::new(x, y);
        let detail = match phase {
            G::Started => Some("touch_start"),
            G::Ended => Some("touch_end"),
            _ => None,
        };
        let took = match detail {
            Some(detail) => injected(detail, || WinitApp::inject_touch(self, finger, phase, at)),
            None => WinitApp::inject_touch(self, finger, phase, at),
        };
        MainContext::request_redraw(self);
        took
    }
    fn stash_file(&mut self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        stash_file(name, bytes)
    }
    fn inject_file(&mut self, input: FileInput, x: f32, y: f32) -> bool {
        use iron_host_winit::app::FileDragStep;
        let step = match input {
            FileInput::Hover(path) => FileDragStep::Over(Some(path)),
            FileInput::Drop(path) => FileDragStep::Dropped(path),
            FileInput::Cancel => FileDragStep::Left,
        };
        let at = iron_engine_core::core::coords::LogicalPoint::new(x, y);
        self.inject_file_drag(step, Some(at));
        MainContext::request_redraw(self);
        true
    }
    fn system_back(&mut self, gesture: BackGesture) -> Result<bool, String> {
        Ok(match gesture {
            BackGesture::Commit => WinitApp::system_back(self),
            BackGesture::Progress(progress) => self.system_back_progress(progress),
            BackGesture::Cancel => self.system_back_cancel(),
        })
    }
    fn is_animating(&self) -> Option<bool> {
        // Work on the conductor's executors is part of what the
        // screen is about to show (a decode, a plot rasterization): the
        // window is not settled while a job is queued or running.
        let executors = iron_engine_runtime::conductor::executor_stats();
        let busy = [&executors.compute, &executors.io]
            .iter()
            .any(|e| e.queued > 0 || e.running > 0);
        Some(WinitApp::is_animating(self) || busy)
    }
    fn animating_by(&mut self) -> Vec<String> {
        WinitApp::animating_by(self)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
    fn clipboard_text(&mut self) -> Result<String, String> {
        iron_platform_detect::shared()
            .clipboard
            .get_text()
            .map_err(|e| e.to_string())
    }
    fn set_clipboard_text(&mut self, text: &str) -> Result<(), String> {
        iron_platform_detect::shared()
            .clipboard
            .set_text(text)
            .map_err(|e| e.to_string())
    }
    fn set_input_recording(&mut self, on: bool) -> bool {
        let recorder = on.then(|| -> iron_host_winit::InputRecorder {
            Box::new(crate::runtime::record_user_input)
        });
        self.set_input_recorder(recorder);
        true
    }
    fn advance_animations(&mut self, by: std::time::Duration) -> bool {
        WinitApp::advance_animations(self, by);
        true
    }
    fn animation_time_pending(&self) -> bool {
        WinitApp::animation_time_pending(self)
    }
    fn set_system(&mut self, change: &SystemChange) -> Result<String, String> {
        let mut done = Vec::new();
        let preferences = iron_engine_core::core::theme::SystemUiPreferences {
            high_contrast: change.high_contrast,
            animations: change.animations,
            transparency: change.reduced_transparency.map(|reduced| !reduced),
            text_scale_percent: change
                .text_scale
                .and_then(iron_host_winit::app::text_scale_percent),
        };
        if preferences != Default::default() {
            self.force_system_preferences(preferences);
            done.push(format!("{preferences:?}"));
        }
        if let Some(scale) = change.scale {
            self.set_scale_override(scale);
            done.push(format!("scale={}", WinitApp::scale_factor(self)));
        }
        if let Some(orientation) = change.orientation {
            if !self.request_screen_orientation(orientation) {
                return Err("this host has no window to turn".to_owned());
            }
            done.push(format!("orientation={orientation:?}"));
        } else if let Some(landscape) = change.landscape {
            if !self.request_orientation(landscape) {
                return Err("this host has no window to turn".to_owned());
            }
            done.push(format!("landscape={landscape}"));
        }
        Ok(done.join(", "))
    }
    fn lifecycle(&mut self, event: LifecycleEvent) -> Result<String, String> {
        match event {
            LifecycleEvent::BackgroundAndBack => {
                self.simulate_background_and_back();
                Ok("went to the background and came back".to_owned())
            }
            LifecycleEvent::MemoryWarning => {
                self.simulate_memory_warning();
                Ok("memory warning delivered".to_owned())
            }
            LifecycleEvent::GpuExhausted => {
                if self.simulate_gpu_exhausted() {
                    Ok("GPU validation fault reported; the error screen shows".to_owned())
                } else {
                    Err("no GPU generation is running".to_owned())
                }
            }
            LifecycleEvent::CloseRequested => Ok(match self.request_close() {
                iron_host_winit::MainCloseOutcome::Closing => {
                    "close requested: nothing kept the window; the app exits".to_owned()
                }
                iron_host_winit::MainCloseOutcome::Vetoed => {
                    "close requested: the close handler answered Cancel; the window stays"
                        .to_owned()
                }
                iron_host_winit::MainCloseOutcome::PanelsKeptOpen => {
                    "close requested: a detached panel cannot close yet; the window stays"
                        .to_owned()
                }
            }),
        }
    }
    fn platform_accessibility(&mut self) -> Option<String> {
        self.platform_accessibility_text()
    }
    fn platform_accessibility_mismatches(&mut self) -> Option<(usize, Vec<String>)> {
        WinitApp::platform_accessibility_mismatches(self)
    }
    fn text_input_state(
        &mut self,
    ) -> Option<Option<iron_engine_core::core::host_bridge::ImeState>> {
        Some(WinitApp::text_input_state(self))
    }
    fn feedback_report(&mut self, since: u64) -> Option<crate::server::FeedbackReport> {
        // What a tool call just caused is handled now, not on the next frame.
        self.handle_feedback_requests();
        let log = self.feedback_log();
        Some(crate::server::FeedbackReport {
            settings: self.feedback_settings(),
            total: log.total(),
            records: log.since(since).copied().collect(),
        })
    }
    fn request_frame_capture(&mut self) -> bool {
        WinitApp::request_frame_capture(self)
    }
    fn take_frame_capture(
        &mut self,
    ) -> Option<Result<iron_host_winit::FrameImage, McpCaptureError>> {
        WinitApp::take_frame_capture(self).map(|r| r.map_err(McpCaptureError::failed))
    }
    fn set_flat_damage(&mut self, on: bool) -> Result<String, String> {
        WinitApp::set_flat_damage(self, on);
        // The frames so far, so a script can tell that partial repaint
        // really ran (an app without telemetry).
        Ok(format!(
            "flat_damage={on} (frames so far: {})",
            self.flat_damage_tally()
        ))
    }
    fn set_stress_rebuild(&mut self, on: bool) -> Result<String, String> {
        if WinitApp::set_stress_rebuild(self, on) {
            Ok(format!("stress_rebuild={on}"))
        } else {
            Err("this app has no stress rebuild (WinitApp::with_on_stress_rebuild)".to_owned())
        }
    }
    fn set_settle_check(&mut self, on: bool) -> Result<String, String> {
        WinitApp::set_settle_check(self, on);
        Ok(format!("settle_check={on}"))
    }
    fn set_keyboard_inset(&mut self, height: f32) -> Result<String, String> {
        WinitApp::set_keyboard_inset(self, height);
        Ok(format!("keyboard_inset={}", WinitApp::keyboard_inset(self)))
    }
    fn reveal(&mut self, id: iron_engine_core::core::widget::WidgetId) -> bool {
        self.reveal_widget(id)
    }
    fn secondary_windows(&self) -> Vec<(u64, String)> {
        self.secondary_window_list()
    }
    fn secondary_tree(
        &self,
        window: u64,
    ) -> Option<iron_engine_core::core::accessibility::AccessibilityTree> {
        self.secondary_window_tree(window)
    }
    fn main_tree(&self) -> Option<iron_engine_core::core::accessibility::AccessibilityTree> {
        self.accessibility_tree.clone()
    }
    fn secondary_action(&mut self, window: u64, action: &SemanticAction) -> bool {
        self.dispatch_secondary_action(window, action)
    }
    fn capture_secondary_rgba(
        &mut self,
        window: u64,
    ) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        let handle = self
            .secondary_native_window_handle(window)
            .ok_or(McpCaptureError::NoSecondaryWindow(window))?;
        iron_platform_detect::shared()
            .window
            .capture_window(handle)
            .map_err(McpCaptureError::failed)
    }
    fn close_secondary(&mut self, window: u64) -> bool {
        self.close_secondary_window(window)
    }
    fn minimize_secondary(&mut self, window: u64, minimized: bool) -> bool {
        self.set_secondary_window_minimized(window, minimized)
    }
    fn request_secondary_capture(&mut self, window: u64) -> bool {
        WinitApp::request_secondary_capture(self, window)
    }
    fn take_secondary_capture(
        &mut self,
        window: u64,
    ) -> Option<Result<iron_host_winit::FrameImage, McpCaptureError>> {
        WinitApp::take_secondary_capture(self, window).map(|r| r.map_err(McpCaptureError::failed))
    }
}

/// Installs the server on `app` (UI thread). The returned app has the frame
/// hook; transports then use [`submit`](crate::runtime::submit).
pub fn install(app: WinitApp, config: McpConfig, hooks: AppHooks) -> WinitApp {
    // Captures through the GPU copy of the frame (every platform).
    let app = if config.allow_capture && config.scopes.contains(crate::auth::Scope::Capture) {
        app.with_frame_capture()
    } else {
        app
    };
    let handle = app.main_handle();
    let McpAttachment {
        switch,
        mut on_tree,
        mut on_frame,
    } = attach::<WinitApp>(handle, config, hooks);
    app.add_semantics_observer(switch, Box::new(move |tree, scale| on_tree(tree, scale)))
        .with_frame_observer(Box::new(move |_| on_frame()))
}

/// Input the server hands to the app is the user's input: while a
/// causality recording is on it is one operation, as a real press is in
/// the host, so its writes, jobs and frame are tied to it.
fn injected<R>(detail: &'static str, f: impl FnOnce() -> R) -> R {
    use iron_engine_runtime::conductor::operation as ops;
    // The app handling it is watched like a real event: a handler that
    // does not return is a hang.
    iron_engine_runtime::observe::hang_turn("event", Some(detail));
    let op = if ops::is_recording() {
        ops::begin_with("input", Some(detail), std::panic::Location::caller())
    } else {
        0
    };
    let result = ops::with_current(op, f);
    iron_engine_runtime::observe::hang_rest();
    ops::end(op, "handled");
    // An action sent for the user was handled: the stage of its latency.
    iron_host_winit::app::note_action_handled();
    result
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// The system Back of an app with no dialog, sheet or menu open is not
    /// taken, so the client is told that the platform would leave the screen.
    #[test]
    fn a_system_back_with_nothing_open_is_not_taken() {
        let mut app = WinitApp::new("MCP test", 400, 300)
            .with_root(iron_engine_core::core::widget::FlexContainer::col());
        for gesture in [
            BackGesture::Progress(0.5),
            BackGesture::Cancel,
            BackGesture::Commit,
        ] {
            let asked = format!("{gesture:?}");
            assert_eq!(
                McpHost::system_back(&mut app, gesture),
                Ok(false),
                "{asked}"
            );
        }
    }
}
