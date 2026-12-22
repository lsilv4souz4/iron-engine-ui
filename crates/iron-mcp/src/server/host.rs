//! The app side of the server: the `McpHost` trait and the input types it receives.
//! Split out of `server.rs`; every public item keeps its
//! `iron_mcp::server` path.

use super::*;

/// A frame read back from the host: width, height and RGBA8 pixels (the same
/// tuple as `FrameImage`).
pub type FrameImage = (u32, u32, Vec<u8>);

/// Why a host could not capture a window ([`McpHost::capture_rgba`],
/// [`McpHost::take_frame_capture`], [`McpHost::capture_secondary_rgba`],
/// [`McpHost::take_secondary_capture`]). The host's own error (the
/// platform's window capture, the GPU frame capture) is the
/// [`source`](std::error::Error::source) of [`McpCaptureError::Failed`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum McpCaptureError {
    /// This host has no window capture for its main window.
    WindowCaptureUnavailable,
    /// This host cannot capture its other windows.
    SecondaryCaptureUnavailable,
    /// No secondary window with this id.
    NoSecondaryWindow(u64),
    /// The capture ran and failed; the host's error.
    Failed(std::sync::Arc<dyn std::error::Error + Send + Sync>),
}

impl McpCaptureError {
    /// [`McpCaptureError::Failed`] from any error, or from a message
    /// (`McpCaptureError::failed("no capture")`).
    pub fn failed(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Failed(std::sync::Arc::from(error.into()))
    }
}

impl std::fmt::Display for McpCaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WindowCaptureUnavailable => {
                f.write_str("window capture is not available on this host")
            }
            Self::SecondaryCaptureUnavailable => {
                f.write_str("this host cannot capture its other windows")
            }
            Self::NoSecondaryWindow(window) => write!(f, "no secondary window {window}"),
            Self::Failed(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for McpCaptureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Failed(error) => Some(error.as_ref()),
            _ => None,
        }
    }
}

/// What a host answers to `read_feedback`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedbackReport {
    /// The app's switch for feedback.
    pub settings: iron_engine_core::core::feedback::FeedbackSettings,
    /// Requests handled in the run, including the ones no longer kept.
    pub total: u64,
    /// The requests asked for, oldest first.
    pub records: Vec<iron_engine_core::core::feedback::FeedbackRecord>,
}

/// What the server needs from the window host (implemented for `WinitApp`
/// with the `winit` feature, and by fakes in tests). Called on the UI thread;
/// [`attach`](crate::attach) installs the server on any host that implements it.
pub trait McpHost {
    /// The UI thread ran a job of the server (instrumentation, not app work);
    /// a host that counts its own jobs leaves it out. No-op by default.
    fn note_instrumentation_job(&mut self) {}
    /// The job changed nothing, so its drain asks for no redraw. No-op by
    /// default.
    fn note_inert_job(&mut self) {}
    /// What the last frame painted, for the contrast rules of
    /// `inspect_audit`. `None` (the default): the audit uses the tree only.
    fn scene_samples(&self) -> Option<iron_engine_core::inspector::SceneSamples> {
        None
    }
    /// Focus, click, set value... on the main window's tree.
    fn dispatch_action(&mut self, action: &SemanticAction) -> bool;
    /// Key press and release by legacy key code (13 Enter, 9 Tab...).
    fn inject_key(&mut self, key_code: u32, ctrl: bool) -> bool;
    /// Committed text to the focused widget.
    fn inject_text(&mut self, text: String) -> bool;
    /// A wheel turn of `dy` dp (positive scrolls up) at logical (`x`, `y`),
    /// delivered like a real wheel to what is under that point.
    fn inject_wheel(&mut self, _x: f32, _y: f32, _dy: f32) -> bool {
        false
    }
    /// Asks for one frame (the semantic tree arrives after it).
    fn request_frame(&mut self);
    /// Asks for the next frame a wait counts, on the display's clock
    /// (one refresh after the last frame, not at once). A host whose frames
    /// are not paced by presenting would otherwise spin while a wait asks
    /// again after every frame. Defaults to [`request_frame`](Self::request_frame).
    fn request_next_frame(&mut self) {
        self.request_frame();
    }
    /// Theme and color tokens.
    fn theme_json(&self) -> Json;
    /// Client area as RGBA8.
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError>;
    /// Telemetry of the run, as JSON text.
    fn telemetry_json(&self) -> Option<String>;
    /// The session's recorder, for `diagnose` and the startup times of
    /// `read_metrics` (`None`: the app runs without telemetry).
    fn telemetry_recorder(&self) -> Option<&iron_engine_core::core::telemetry::TelemetryRecorder> {
        None
    }
    /// The request being handled reads counters and changes nothing:
    /// the host does not redraw or tick because of it.
    fn note_inert_request(&mut self) {}
    /// Takes the keyboard focus from whatever has it (a deliberate
    /// rebuild of the page follows).
    fn clear_focus(&mut self) {}
    /// Starts a new measurement phase of the telemetry (frames,
    /// input, pages; the session identity stays). `false` without telemetry.
    fn telemetry_reset(&mut self) -> bool {
        false
    }
    /// Work counters of the attached diagnostics, for `inspect_idle`.
    fn frame_counters(&self) -> Option<iron_engine_core::core::diagnostics::FrameCounters> {
        None
    }
    /// Rest frames by owner over the run, `(owner, idle, visible)`
    /// (the telemetry's `rest_owner_totals`), for `inspect_idle`. `None`
    /// without telemetry.
    fn rest_owners(&self) -> Option<Vec<(&'static str, u64, u64)>> {
        None
    }
    /// A pointer move, press or release at logical (`x`, `y`) dp, delivered
    /// like the real mouse (hover, press, capture, drag).
    fn inject_pointer(&mut self, _input: PointerInput, _x: f32, _y: f32) -> bool {
        false
    }
    /// Applies the fields set in `change` (theme, locale, direction,
    /// motion); returns what changed.
    fn set_environment(&mut self, _change: &EnvironmentChange) -> Result<String, String> {
        Err("this host cannot change its environment".to_owned())
    }
    /// Asks for a client area of `width` x `height` dp.
    fn resize_window(&mut self, _width: f32, _height: f32) -> bool {
        false
    }
    /// Device pixels per dp of the captured window (crops node captures).
    fn scale_factor(&self) -> f32 {
        1.0
    }
    /// Whether the window draws frames now. `false` in the background,
    /// minimized or hidden, and while the GPU cannot be recovered
    /// and the host shows its error screen: calls that wait for a frame fail at once instead
    /// of hanging until the client times out. `true` by default.
    fn draws_frames(&self) -> bool {
        true
    }
    /// A pointer move, press or release with any button at logical
    /// (`x`, `y`). By default only the primary button, through
    /// [`inject_pointer`](Self::inject_pointer).
    fn inject_pointer_button(
        &mut self,
        input: PointerInput,
        button: PointerButton,
        x: f32,
        y: f32,
    ) -> bool {
        button == PointerButton::Primary && self.inject_pointer(input, x, y)
    }
    /// A key press and release with any modifiers. By default only Ctrl,
    /// through [`inject_key`](Self::inject_key).
    fn inject_key_with(&mut self, key_code: u32, mods: KeyModifiers) -> bool {
        !mods.shift && !mods.alt && self.inject_key(key_code, mods.ctrl)
    }
    /// A wheel turn of `dx`, `dy` dp at logical (`x`, `y`). By default only
    /// vertical, through [`inject_wheel`](Self::inject_wheel).
    fn inject_wheel_xy(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        dx == 0.0 && self.inject_wheel(x, y, dy)
    }
    /// Composition text of the input method (empty text clears it), with
    /// the cursor as a byte range.
    fn inject_preedit(&mut self, _text: String, _cursor: Option<(usize, usize)>) -> bool {
        false
    }
    /// One finger (`finger` tells contacts apart) at logical (`x`, `y`),
    /// through the host's real touch path.
    fn inject_touch(&mut self, _finger: u64, _phase: TouchPhase, _x: f32, _y: f32) -> bool {
        false
    }
    /// Keeps `bytes` as a file the host can drop (the web has no paths);
    /// returns the path to give [`inject_file`](Self::inject_file).
    fn stash_file(&mut self, _name: &str, _bytes: Vec<u8>) -> Result<String, String> {
        Err("this host cannot take file contents; give a path".to_owned())
    }
    /// A file dragged over, dropped on or taken away from logical (`x`, `y`).
    fn inject_file(&mut self, _input: FileInput, _x: f32, _y: f32) -> bool {
        false
    }
    /// The system Back: `Ok(true)` when something (a dialog, a sheet) took it.
    fn system_back(&mut self, _gesture: BackGesture) -> Result<bool, String> {
        Err("this host has no system back".to_owned())
    }
    /// Whether the screen may still change by itself (an animation runs or
    /// its settle frame is owed). `None`: the host cannot tell.
    fn is_animating(&self) -> Option<bool> {
        None
    }
    /// What keeps [`is_animating`](Self::is_animating) true, by name. Asked
    /// while a wait takes long; the host may start its notes at the first call.
    fn animating_by(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// Text of the system clipboard.
    fn clipboard_text(&mut self) -> Result<String, String> {
        Err("this host has no clipboard".to_owned())
    }
    /// Replaces the text of the system clipboard.
    fn set_clipboard_text(&mut self, _text: &str) -> Result<(), String> {
        Err("this host has no clipboard".to_owned())
    }
    /// Starts or stops handing the user's own input to
    /// [`McpServer::record_user_input`]; `false` when the host cannot.
    fn set_input_recording(&mut self, _on: bool) -> bool {
        false
    }
    /// The clock moved forward by `by` while frozen: animations must play
    /// that much time, in steps. `false` when the host cannot.
    fn advance_animations(&mut self, _by: std::time::Duration) -> bool {
        false
    }
    /// Animation time given by [`advance_animations`](Self::advance_animations)
    /// that frames have not played yet.
    fn animation_time_pending(&self) -> bool {
        false
    }
    /// Applies the fields set in `change`; returns what changed.
    fn set_system(&mut self, _change: &SystemChange) -> Result<String, String> {
        Err("this host cannot change system settings".to_owned())
    }
    /// A life-cycle event, as the system would send it.
    fn lifecycle(&mut self, _event: LifecycleEvent) -> Result<String, String> {
        Err("this host cannot simulate life-cycle events".to_owned())
    }
    /// The focused text field as last handed to the platform's keyboard
    /// (its id, caret and text input traits); the inner `None` while no text
    /// field has the focus. The outer `None` (the default): this host does
    /// not report it.
    fn text_input_state(
        &mut self,
    ) -> Option<Option<iron_engine_core::core::host_bridge::ImeState>> {
        None
    }
    /// The feedback requests the host handled (pending ones are handled
    /// first), the ones after `since` only, with the app's settings. `None`
    /// (the default): this host has no feedback service.
    fn feedback_report(&mut self, _since: u64) -> Option<FeedbackReport> {
        None
    }
    /// The tree the platform's screen reader receives, as text (`None`: this
    /// host has no platform accessibility bridge).
    fn platform_accessibility(&mut self) -> Option<String> {
        None
    }
    /// Where the platform tree differs from what the widgets declared, one
    /// line per difference, and how many nodes were compared (`None`: this
    /// host has no platform accessibility bridge, or no tree yet).
    fn platform_accessibility_mismatches(&mut self) -> Option<(usize, Vec<String>)> {
        None
    }
    /// Asks for a copy of the next presented frame (through the GPU, on
    /// every platform). `false`: this host cannot, use
    /// [`capture_rgba`](Self::capture_rgba).
    fn request_frame_capture(&mut self) -> bool {
        false
    }
    /// The frame asked for by [`request_frame_capture`](Self::request_frame_capture)
    /// as `(width, height, RGBA8)`, once ready.
    fn take_frame_capture(&mut self) -> Option<Result<FrameImage, McpCaptureError>> {
        None
    }
    /// Scrolls node `id` into view (the scroll views around it reveal it,
    /// as keyboard focus does). `false` when nothing scrolled.
    fn reveal(&mut self, _id: WidgetId) -> bool {
        false
    }
    /// Turns the app's per-frame rebuild (stress test) on or off.
    fn set_stress_rebuild(&mut self, _on: bool) -> Result<String, String> {
        Err("this app has no stress rebuild (WinitApp::with_on_stress_rebuild)".to_owned())
    }
    /// Turns partial repaint of flat frames on or off (the next frame is
    /// drawn whole), to compare the frame built region by region with one
    /// drawn whole.
    fn set_flat_damage(&mut self, _on: bool) -> Result<String, String> {
        Err("this host has no partial repaint switch".to_owned())
    }
    /// Turns the settled-frame check on or off: every frame drawn at
    /// rest is drawn again from scratch, and a difference between the two is
    /// a `frame_not_settled` fault.
    fn set_settle_check(&mut self, _on: bool) -> Result<String, String> {
        Err("this host has no settled-frame check".to_owned())
    }
    /// Sets the on-screen keyboard height in dp (0 hides it), as the system would.
    fn set_keyboard_inset(&mut self, _height: f32) -> Result<String, String> {
        Err("this host has no keyboard inset".to_owned())
    }
    /// The app's other native windows as `(id, title)`.
    fn secondary_windows(&self) -> Vec<(u64, String)> {
        Vec::new()
    }
    /// The accessibility tree of secondary window `window`.
    fn secondary_tree(&self, _window: u64) -> Option<AccessibilityTree> {
        None
    }
    /// The main window's accessibility tree as the host has it now, for a
    /// tool answered without a frame. `None` by default.
    fn main_tree(&self) -> Option<AccessibilityTree> {
        None
    }
    /// The pixels of secondary window `window` (RGBA rows, top
    /// down), as the platform's window capture copies them.
    fn capture_secondary_rgba(
        &mut self,
        _window: u64,
    ) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Err(McpCaptureError::SecondaryCaptureUnavailable)
    }
    /// Asks for a copy of the next frame of secondary window
    /// `window` through the GPU, as [`request_frame_capture`](Self::request_frame_capture)
    /// does for the main window. `false`: this host or window cannot, use
    /// [`capture_secondary_rgba`](Self::capture_secondary_rgba).
    fn request_secondary_capture(&mut self, _window: u64) -> bool {
        false
    }
    /// The frame asked for by
    /// [`request_secondary_capture`](Self::request_secondary_capture), once ready.
    fn take_secondary_capture(
        &mut self,
        _window: u64,
    ) -> Option<Result<FrameImage, McpCaptureError>> {
        None
    }
    /// Closes secondary window `window` as its close button does.
    fn close_secondary(&mut self, _window: u64) -> bool {
        false
    }
    /// Minimizes secondary window `window` (`false`: restores it).
    fn minimize_secondary(&mut self, _window: u64, _minimized: bool) -> bool {
        false
    }
    /// A semantic action in secondary window `window`.
    fn secondary_action(&mut self, _window: u64, _action: &SemanticAction) -> bool {
        false
    }
}

/// What `set_system` asks to change; `None` keeps the current value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemChange {
    /// High contrast colors.
    pub high_contrast: Option<bool>,
    /// Text size, 1.0 = normal (0.5 to 3).
    pub text_scale: Option<f32>,
    /// Reduced transparency (no glass, opaque bars).
    pub reduced_transparency: Option<bool>,
    /// System animations on (`false`: the system asks for reduced motion).
    pub animations: Option<bool>,
    /// Device pixels per dp: `Some(Some(s))` forces it, `Some(None)` goes back
    /// to the system's.
    pub scale: Option<Option<f32>>,
    /// Landscape (`true`) or portrait.
    pub landscape: Option<bool>,
    /// The orientation asked for, reversed ones and "follow the
    /// sensor again" included; when set, it wins over `landscape`.
    pub orientation: Option<iron_platform::ScreenOrientation>,
}

/// Life-cycle events of [`McpHost::lifecycle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleEvent {
    /// The app goes to the background and comes back.
    BackgroundAndBack,
    /// The system asks the app to free memory.
    MemoryWarning,
    /// The GPU fails on every generation recovery starts (a validation
    /// fault that comes back) until the attempt budget is used up: the host
    /// shows its error screen, whose "Try again" starts the GPU again.
    GpuExhausted,
    /// The user closes the main window (its close button, Alt+F4): the
    /// app's close handler decides, and when nothing keeps the window the
    /// app shuts down as it would by hand.
    CloseRequested,
}

/// Mouse button of [`McpHost::inject_pointer_button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    /// Left button (or the only one).
    Primary,
    /// Middle button.
    Middle,
    /// Right button (context menus).
    Secondary,
}

/// Modifiers of [`McpHost::inject_key_with`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyModifiers {
    /// Shift held.
    pub shift: bool,
    /// The action modifier (Ctrl; Cmd on macOS) held.
    pub ctrl: bool,
    /// Alt (Option) held.
    pub alt: bool,
}

/// Phase of one finger of [`McpHost::inject_touch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    /// The finger touches the screen.
    Down,
    /// The finger moves.
    Move,
    /// The finger leaves the screen.
    Up,
    /// The system took the touch away.
    Cancel,
}

/// File drag of [`McpHost::inject_file`]: one event per file, as the
/// platforms deliver them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileInput {
    /// A file at this path is dragged over the window.
    Hover(String),
    /// The file at this path is dropped.
    Drop(String),
    /// The drag left the window without dropping.
    Cancel,
}

/// The system Back of [`McpHost::system_back`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackGesture {
    /// Back is pressed (or the gesture is committed).
    Commit,
    /// The predictive Back gesture is at this progress, 0 to 1.
    Progress(f32),
    /// The predictive Back gesture was cancelled.
    Cancel,
}

/// Pointer input of [`McpHost::inject_pointer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerInput {
    /// The pointer moves to the point (hover, or drag while pressed).
    Move,
    /// The primary button goes down at the point.
    Press,
    /// The primary button goes up at the point.
    Release,
}

/// What `set_environment` asks to change; `None` keeps the current value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentChange {
    /// Dark (`true`) or light theme.
    pub dark: Option<bool>,
    /// Locale tag of [`iron_engine_core::locale::Locale::ALL`] (`"en-US"`...).
    pub locale: Option<&'static str>,
    /// Right-to-left text direction.
    pub rtl: Option<bool>,
    /// Reduced motion.
    pub reduced_motion: Option<bool>,
    /// Visual profile every facet is taken from.
    pub profile: Option<md3_design::ProfileKind>,
    /// Single facets taken from a profile, applied after [`Self::profile`].
    pub facets: Vec<(md3_design::Facet, md3_design::ProfileKind)>,
}

#[cfg(test)]
mod capture_error_tests {
    use super::McpCaptureError;
    use std::error::Error as _;

    #[test]
    fn mcp_capture_error_variants_and_text() {
        let failed = McpCaptureError::failed("no 2d context");
        assert!(matches!(failed, McpCaptureError::Failed(_)));
        assert_eq!(failed.to_string(), "no 2d context");
        assert_eq!(
            failed.source().map(ToString::to_string).as_deref(),
            Some("no 2d context")
        );
        assert_eq!(
            McpCaptureError::NoSecondaryWindow(7).to_string(),
            "no secondary window 7"
        );
        assert_eq!(
            McpCaptureError::WindowCaptureUnavailable.to_string(),
            "window capture is not available on this host"
        );
        assert_eq!(
            McpCaptureError::SecondaryCaptureUnavailable.to_string(),
            "this host cannot capture its other windows"
        );
        assert!(McpCaptureError::NoSecondaryWindow(7).source().is_none());
    }
}
