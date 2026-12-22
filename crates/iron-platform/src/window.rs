//! Native window and process queries.

use crate::PlatformResult;
use std::time::Duration;

/// Borrowed numeric identity of a native window (HWND on Windows).
/// Never transfers ownership and may become invalid after returning.
pub type NativeWindowHandle = isize;

static MAIN_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Records the application's main window (the host does it when the
/// window is created; `None` clears it). Native dialogs without an explicit
/// owner are parented to it.
pub fn set_main_window(window: Option<NativeWindowHandle>) {
    MAIN_WINDOW.store(window.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
}

/// The main window recorded by the host, if any.
pub fn main_window() -> Option<NativeWindowHandle> {
    let handle = MAIN_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    (handle != 0).then_some(handle)
}

/// What the platform can answer; avoids `cfg` in callers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowCapabilities {
    /// Global pointer position (needed for native panel dragging).
    pub pointer_position: bool,
    /// Top-level window under a screen point.
    pub window_at_point: bool,
    /// Mouse capture of the current thread.
    pub mouse_capture: bool,
    /// User pointer metrics (double click, drag threshold).
    pub pointer_metrics: bool,
    /// Areas occupied by the system ([`NativeWindowQueries::safe_area`]).
    pub safe_area: bool,
}

/// Activity state of the app or of one of its scenes, as the
/// system sees it now (iOS: `UIApplicationState` and
/// `UISceneActivationState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActivityState {
    /// On screen and receiving events.
    ForegroundActive,
    /// On screen but not receiving events (a system alert, a banner, Control
    /// Center, the app switcher, a transition).
    ForegroundInactive,
    /// Not on screen.
    Background,
    /// A scene not attached to the app yet.
    Unattached,
}

/// What the system says about the app and the scene of a
/// window, read now. Used to correlate the host lifecycle with the native
/// one and to resume when the host missed the "became active" notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppActivity {
    /// The application as a whole.
    pub application: ActivityState,
    /// The scene of the window, where the platform has scenes.
    pub scene: Option<ActivityState>,
}

impl AppActivity {
    /// `true` when the app and its scene (if any) are on screen and
    /// receiving events.
    pub fn is_foreground_active(&self) -> bool {
        self.application == ActivityState::ForegroundActive
            && self
                .scene
                .is_none_or(|scene| scene == ActivityState::ForegroundActive)
    }
}

/// Window strips covered by the system (status bar, gesture or
/// navigation bar, camera cutout), in physical pixels from each
/// edge. The interface root applies this as inner margin; zero on all
/// edges is a window with nothing on top.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SafeAreaInsets {
    /// Strip at the top.
    pub top: f32,
    /// Strip on the right.
    pub right: f32,
    /// Strip at the bottom.
    pub bottom: f32,
    /// Strip on the left.
    pub left: f32,
}

impl SafeAreaInsets {
    /// The same strips in logical units, with `scale` pixels per dp.
    pub fn to_logical(self, scale: f32) -> Self {
        if !(scale.is_finite() && scale > 0.0) {
            return self;
        }
        Self {
            top: self.top / scale,
            right: self.right / scale,
            bottom: self.bottom / scale,
            left: self.left / scale,
        }
    }
}

impl WindowCapabilities {
    /// Native panel dragging needs the first three.
    pub fn supports_native_panel_drag(&self) -> bool {
        self.pointer_position && self.window_at_point && self.mouse_capture
    }
}

/// User pointer metrics, in logical units (dp).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerMetrics {
    /// Maximum interval between the two clicks of a double click.
    pub double_click: Duration,
    /// Minimum distance, in dp, to start a drag.
    pub drag_threshold_dp: f32,
    /// Position tolerance, in dp, between the clicks of a double click.
    pub double_click_slop_dp: f32,
}

/// Read-only queries; call them on the UI thread.
pub trait NativeWindowQueries: Send + Sync {
    /// Platform name written in the `Unsupported` errors of the default
    /// methods of this trait. A platform that answers with those defaults
    /// overrides only this method, so no default can name a wrong platform.
    fn window_platform(&self) -> &'static str {
        "this platform"
    }
    /// Which queries this platform knows how to answer.
    fn capabilities(&self) -> WindowCapabilities;
    /// Physical pointer position on screen (may be negative with several monitors).
    fn pointer_screen(&self) -> Option<[i32; 2]>;
    /// Top-level root window at the point, respecting third-party applications.
    fn top_window_at(&self, point: [i32; 2]) -> Option<NativeWindowHandle>;
    /// Window that captures the mouse on the calling thread.
    fn captured_window(&self) -> Option<NativeWindowHandle>;
    /// User pointer metrics.
    fn pointer_metrics(&self) -> PlatformResult<PointerMetrics>;
    /// Excludes (`true`) or re-includes the window in screen captures and
    /// recordings (Windows: `SetWindowDisplayAffinity`). The default
    /// responds `Unsupported`.
    fn set_capture_protection(
        &self,
        _window: NativeWindowHandle,
        _protected: bool,
    ) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "capture_protection",
            self.window_platform(),
        ))
    }
    /// Width, height and RGBA pixels (rows from top to bottom) of the
    /// window's client area. The default responds `Unsupported`.
    fn capture_window(&self, _window: NativeWindowHandle) -> PlatformResult<(u32, u32, Vec<u8>)> {
        Err(crate::PlatformError::unsupported(
            "window_capture",
            self.window_platform(),
        ))
    }
    /// Shows `rgba` (`width` × `height` pixels, RGBA rows top to
    /// bottom, opaque) in the window's client area without the GPU. The
    /// host uses it for the error screen when the GPU cannot be recovered;
    /// the window's GPU surface must already be released. The default
    /// responds `Unsupported`.
    fn present_pixels(
        &self,
        _window: NativeWindowHandle,
        _width: u32,
        _height: u32,
        _rgba: &[u8],
    ) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "present_pixels",
            self.window_platform(),
        ))
    }
    /// The window goes back to the GPU: whatever
    /// [`present_pixels`](Self::present_pixels) left over it is taken away
    /// (Windows: the child window that shows the pixels, which would cover the
    /// new GPU surface). The default does nothing.
    fn end_present_pixels(&self, _window: NativeWindowHandle) -> PlatformResult<()> {
        Ok(())
    }
    /// Asks the user's attention for the window without stealing the
    /// focus (Windows: flashes the taskbar button with `FlashWindowEx`). The
    /// default responds `Unsupported`.
    fn request_attention(&self, _window: NativeWindowHandle) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "request_attention",
            self.window_platform(),
        ))
    }
    /// Window strips covered by the system, read now. Read again
    /// when the window changes size or orientation, or when the
    /// platform notifies (on Android, the configuration change). The default
    /// responds `Unsupported`; desktop windows have nothing to reserve.
    fn safe_area(&self, _window: NativeWindowHandle) -> PlatformResult<SafeAreaInsets> {
        Err(crate::PlatformError::unsupported(
            "safe_area",
            self.window_platform(),
        ))
    }
    /// Height in pixels of the on-screen keyboard over the bottom of
    /// `window`, read now (0 when hidden). The keyboard moves without
    /// resizing an edge-to-edge window, so the host reads it again for a
    /// moment after the text input opens or closes. The default responds
    /// `Unsupported`; desktop keyboards take no room.
    fn keyboard_inset(&self, _window: NativeWindowHandle) -> PlatformResult<f32> {
        Err(crate::PlatformError::unsupported(
            "keyboard_inset",
            self.window_platform(),
        ))
    }
    /// Colors the clock and icons the system draws over `window` for a
    /// `dark` or light app under them (Android: the appearance of the status
    /// and navigation bars). The default responds `Unsupported`.
    fn set_system_bars_over(&self, _window: NativeWindowHandle, _dark: bool) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "set_system_bars_over",
            self.window_platform(),
        ))
    }
    /// `false` while the view that draws `window` is out of its
    /// window (iOS: a full-screen modal such as the photo picker took the
    /// screen, and `nextDrawable` would block the main thread for up to a
    /// second). The host skips taking the screen image until it is back.
    /// `0` is the registered main window. The default responds
    /// `Unsupported`, which the host reads as "on screen".
    fn view_in_window(&self, _window: NativeWindowHandle) -> PlatformResult<bool> {
        Err(crate::PlatformError::unsupported(
            "view_in_window",
            self.window_platform(),
        ))
    }
    /// Tells the assistive technologies (VoiceOver, XCTest)
    /// that the whole screen changed, so they read the tree again (iOS:
    /// `UIAccessibilityScreenChangedNotification`). The host calls it after
    /// the full tree went out on return to the foreground. The default
    /// responds `Unsupported`.
    fn post_screen_changed(&self) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "post_screen_changed",
            self.window_platform(),
        ))
    }
    /// The app's and `window`'s scene activity, read now (iOS:
    /// `UIApplication.applicationState` and the window scene's
    /// `activationState`). `0` is the registered main window. Main thread
    /// only. The default responds `Unsupported`.
    fn app_activity(&self, _window: NativeWindowHandle) -> PlatformResult<AppActivity> {
        Err(crate::PlatformError::unsupported(
            "app_activity",
            self.window_platform(),
        ))
    }

    /// Tells the system keyboard of `window` what the focused text field
    /// expects (keyboard layout, autofill, Enter key, capitalization,
    /// correction, secrecy), where native code can configure it (iOS:
    /// `UITextInputTraits` of the window's view). The host calls it when the
    /// focused text field or its hints change, and with `None` to give the
    /// keyboard back to the system's own defaults (no text field has the
    /// focus, or the field declares nothing). The default responds
    /// `Unsupported`.
    fn set_text_input_hints(
        &self,
        _window: NativeWindowHandle,
        _hints: Option<&crate::TextInputHints>,
    ) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "text_input_hints",
            self.window_platform(),
        ))
    }

    /// Asks the system to show `window` in `orientation`, where the
    /// screen turns and not the window (Android:
    /// `Activity.setRequestedOrientation`). The default responds
    /// `Unsupported`; desktop windows are resized instead.
    fn request_screen_orientation(
        &self,
        _window: NativeWindowHandle,
        _orientation: ScreenOrientation,
    ) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "request_screen_orientation",
            self.window_platform(),
        ))
    }
    /// Tells the system where the app-drawn title bar keeps its
    /// window buttons, so it can treat them as its own. On Windows 11 the
    /// maximize button then shows the snap layouts menu on hover, and a
    /// click on it maximizes or restores the window there (the app's widget
    /// does not get the pointer over that area). `on_hover` is called on the
    /// window's thread when the pointer enters (`true`) or leaves the button
    /// area, so the app can light its button. Call it again whenever the
    /// regions move; `TitleBarRegions::default()` turns it off. The default
    /// responds `Unsupported`.
    fn set_title_bar_regions(
        &self,
        _window: NativeWindowHandle,
        _regions: TitleBarRegions,
        _on_hover: TitleBarHoverFn,
    ) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "title_bar_regions",
            self.window_platform(),
        ))
    }
    /// Fills `window`, which was created transparent, with a material of the
    /// system in its `dark` or light version; called again when that changes.
    /// The default responds `Unsupported`, and the host keeps the window
    /// opaque.
    fn set_window_material(
        &self,
        _window: NativeWindowHandle,
        _material: WindowMaterial,
        _dark: bool,
    ) -> PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "window_material",
            self.window_platform(),
        ))
    }
    /// What the user asked the system to do on a double click of a
    /// window's title bar, read now (macOS: "Double-click a window's title bar
    /// to" in Desktop & Dock, the `AppleActionOnDoubleClick` default, falling
    /// back to the older `AppleMiniaturizeOnDoubleClick`). An app-drawn title
    /// bar follows it. The default responds `Unsupported`; the host then
    /// toggles maximize, as Windows does.
    fn title_bar_double_click_action(&self) -> PlatformResult<TitleBarDoubleClickAction> {
        Err(crate::PlatformError::unsupported(
            "title_bar_double_click_action",
            self.window_platform(),
        ))
    }

    /// How long ago the system generated the input event the calling thread
    /// is handling now, for the time an event waited before the app received
    /// it. Meaningful only while handling one. `None` where the system does
    /// not say (default).
    fn input_event_age(&self) -> Option<Duration> {
        None
    }

    /// The clock of the screen's refreshes, to tell when a frame handed over
    /// now can be shown. `None` where the system does not say (default).
    fn refresh_timing(&self) -> Option<RefreshTiming> {
        None
    }

    /// Something another thread can call to read the stack of the calling
    /// thread at that moment (where the UI thread is while it does not
    /// answer). `None` where the system gives no such thing (default).
    fn thread_stack_reader(&self) -> Option<ThreadStackReader> {
        None
    }
}

/// Reads the stack of one thread from another: the frames, the innermost
/// first, or why there are none.
pub type ThreadStackReader =
    std::sync::Arc<dyn Fn() -> Result<Vec<String>, &'static str> + Send + Sync>;

/// The clock of the screen's refreshes, read now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshTiming {
    /// Time since the last refresh.
    pub since_refresh: Duration,
    /// Time between two refreshes.
    pub interval: Duration,
}

impl RefreshTiming {
    /// Time until the next refresh.
    pub fn until_next(&self) -> Duration {
        let (since, interval) = (self.since_refresh.as_nanos(), self.interval.as_nanos());
        if interval == 0 {
            return Duration::ZERO;
        }
        let left = interval - since % interval;
        Duration::from_nanos(u64::try_from(left).unwrap_or(u64::MAX))
    }
}

/// What fills a window behind the app's content.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WindowMaterial {
    /// The theme's background color.
    #[default]
    Solid,
    /// A soft tint of the user's wallpaper, for a main window (Windows 11:
    /// Mica; macOS: the material of a window's background).
    Wallpaper,
    /// A stronger tint of the wallpaper, for a window with tabs in its title
    /// bar (Windows 11: Mica Alt; macOS: the material of a sidebar).
    WallpaperStrong,
    /// Whatever is behind the window, blurred, for a panel that comes and
    /// goes (Windows 11: Acrylic; macOS: the material of a menu).
    Blurred,
}

/// The system action for a double click on a window's title bar
/// ([`NativeWindowQueries::title_bar_double_click_action`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TitleBarDoubleClickAction {
    /// Maximize the window, or restore it (macOS: zoom or fill).
    #[default]
    Maximize,
    /// Minimize the window into the Dock or the taskbar.
    Minimize,
    /// Do nothing.
    None,
}

impl TitleBarDoubleClickAction {
    /// Reads the macOS defaults: `action` is `AppleActionOnDoubleClick`
    /// ("Maximize", "Fill", "Minimize" or "None"); when it is missing or
    /// unknown, `miniaturize` (`AppleMiniaturizeOnDoubleClick`) set to `true`
    /// means minimize. Anything else zooms, the system default.
    pub fn from_macos_defaults(action: Option<&str>, miniaturize: Option<bool>) -> Self {
        match action.map(str::trim) {
            Some(value) if value.eq_ignore_ascii_case("minimize") => Self::Minimize,
            Some(value) if value.eq_ignore_ascii_case("none") => Self::None,
            Some(value)
                if value.eq_ignore_ascii_case("maximize")
                    || value.eq_ignore_ascii_case("fill")
                    || value.eq_ignore_ascii_case("zoom") =>
            {
                Self::Maximize
            }
            _ if miniaturize == Some(true) => Self::Minimize,
            _ => Self::Maximize,
        }
    }
}

/// Areas of an app-drawn title bar that the system must know about,
/// in physical pixels of the window's client area.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TitleBarRegions {
    /// The maximize button, `[x, y, width, height]`; `None` when there is none.
    pub maximize_button: Option<[i32; 4]>,
}

/// Called when the pointer enters (`true`) or leaves (`false`) the
/// maximize button area handled by the system
/// ([`NativeWindowQueries::set_title_bar_regions`]).
pub type TitleBarHoverFn = std::sync::Arc<dyn Fn(bool) + Send + Sync>;

/// Orientation an app (or a test) asks of the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ScreenOrientation {
    /// Follow the sensor and the user's rotation setting again.
    #[default]
    Unspecified,
    /// Taller than wide, the usual way up.
    Portrait,
    /// Wider than tall, the usual way round.
    Landscape,
    /// Portrait upside down.
    ReversePortrait,
    /// Landscape turned the other way.
    ReverseLandscape,
}

impl ScreenOrientation {
    /// Wider than tall (`None` when the sensor decides).
    pub fn is_landscape(self) -> Option<bool> {
        match self {
            Self::Unspecified => None,
            Self::Landscape | Self::ReverseLandscape => Some(true),
            Self::Portrait | Self::ReversePortrait => Some(false),
        }
    }
}

/// Process metrics for idle probes.
pub trait ProcessMetrics: Send + Sync {
    /// Platform name written in the `Unsupported` errors of the default
    /// methods of this trait (see [`NativeWindowQueries::window_platform`]).
    fn process_platform(&self) -> &'static str {
        "this platform"
    }
    /// CPU of user + kernel consumed by the process; `None` is unavailable, never zero.
    fn cpu_time(&self) -> Option<Duration>;
    /// Memory of the process resident in RAM (working set), in bytes;
    /// `None` where the platform does not tell. Default: `None`.
    fn resident_bytes(&self) -> Option<u64> {
        None
    }
    /// Everything the platform tells about the process, read now. Default:
    /// what [`cpu_time`](Self::cpu_time) and
    /// [`resident_bytes`](Self::resident_bytes) give (the whole CPU time as
    /// user time).
    fn sample(&self) -> crate::ProcessSample {
        crate::ProcessSample {
            cpu_user: self.cpu_time(),
            resident_bytes: self.resident_bytes(),
            ..crate::ProcessSample::default()
        }
    }
    /// The kind of core the calling thread runs on now. `None` where every
    /// core is the same or the platform does not tell (default). Two times
    /// measured on different kinds do not compare.
    fn core_kind(&self) -> Option<crate::CoreKind> {
        None
    }
    /// What the process uses of the GPU as the system counts it; rates are
    /// since the reading before. `None` where the platform does not tell
    /// (default). The first call may load a system library.
    fn gpu_usage(&self) -> Option<crate::GpuProcessUsage> {
        None
    }
    /// Calls `notice`, from any thread, each time the system runs out of
    /// memory; the last one given is the one called. Default: unsupported
    /// (Android and iOS tell the app through its event loop).
    fn watch_low_memory(&self, _notice: crate::WakeFn) -> crate::PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "watch_low_memory",
            self.process_platform(),
        ))
    }
    /// Stack reserved for the calling thread, in bytes; `None` where the
    /// platform does not tell. The host reads it on the UI thread: Windows
    /// gives the main thread 1 MB unless the executable asks for more, and
    /// debug builds of deep screens overflow it. Default: `None`.
    fn thread_stack_bytes(&self) -> Option<u64> {
        None
    }
    /// Returns the process's idle pages to the system (only changes the
    /// task manager number; they come back on demand). Default:
    /// unsupported.
    fn trim_working_set(&self) -> crate::PlatformResult<()> {
        Err(crate::PlatformError::unsupported(
            "trim_working_set",
            self.process_platform(),
        ))
    }
}

/// `utime + stime` (in clock ticks) of a `/proc/<pid>/stat` line, as
/// Linux and Android report it. The process name (field 2) sits between
/// parentheses and may contain spaces and parentheses: counting starts after
/// the last `)`.
pub fn cpu_ticks_from_proc_stat(stat: &str) -> Option<u64> {
    let after_name = stat.get(stat.rfind(')')? + 1..)?;
    // After the name come field 3 (`state`) onwards; `utime` is field 14 and
    // `stime` field 15, that is, indices 11 and 12 of this list.
    let mut fields = after_name.split_ascii_whitespace().skip(11);
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    utime.checked_add(stime)
}

/// Clock ticks as a duration, with `ticks_per_second` (`CLK_TCK`) from
/// the system. `None` when it is zero or the product overflows.
pub fn clock_ticks_to_duration(ticks: u64, ticks_per_second: u64) -> Option<std::time::Duration> {
    if ticks_per_second == 0 {
        return None;
    }
    let seconds = ticks / ticks_per_second;
    let rest = ticks % ticks_per_second;
    let nanos = rest.checked_mul(1_000_000_000)? / ticks_per_second;
    Some(std::time::Duration::from_secs(seconds) + std::time::Duration::from_nanos(nanos))
}

/// Resident memory in bytes from the text of `/proc/self/status`
/// (`VmRSS:   12345 kB`), as Linux and Android report it.
pub fn resident_bytes_from_proc_status(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line
        .trim_start_matches("VmRSS:")
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    kb.checked_mul(1024)
}

#[cfg(test)]
mod resident_tests {
    #[test]
    fn proc_stat_ticks_skip_a_name_with_spaces_and_parentheses() {
        let stat = "42 (my (odd) app) S 1 2 3 4 5 6 7 8 9 10 250 50 0 0 20 0 1";
        assert_eq!(super::cpu_ticks_from_proc_stat(stat), Some(300));
        assert_eq!(super::cpu_ticks_from_proc_stat("no name here"), None);
        assert_eq!(super::cpu_ticks_from_proc_stat("1 (x) S 1"), None);
        assert_eq!(
            super::clock_ticks_to_duration(250, 100),
            Some(std::time::Duration::from_millis(2500))
        );
        assert_eq!(super::clock_ticks_to_duration(1, 0), None);
    }

    #[test]
    fn vm_rss_is_read_in_bytes() {
        let status = "Name:\tapp\nVmPeak:\t  900 kB\nVmRSS:\t  51200 kB\nThreads:\t9\n";
        assert_eq!(
            super::resident_bytes_from_proc_status(status),
            Some(51200 * 1024)
        );
        assert_eq!(super::resident_bytes_from_proc_status("Name: x\n"), None);
    }
}

#[cfg(test)]
mod double_click_tests {
    use super::TitleBarDoubleClickAction as Action;

    #[test]
    fn macos_double_click_preference_maps_to_an_action() {
        assert_eq!(
            Action::from_macos_defaults(Some("Maximize"), None),
            Action::Maximize
        );
        assert_eq!(
            Action::from_macos_defaults(Some("Fill"), None),
            Action::Maximize
        );
        assert_eq!(
            Action::from_macos_defaults(Some("Minimize"), Some(false)),
            Action::Minimize
        );
        assert_eq!(
            Action::from_macos_defaults(Some("None"), Some(true)),
            Action::None
        );
        assert_eq!(
            Action::from_macos_defaults(None, Some(true)),
            Action::Minimize,
            "older systems: AppleMiniaturizeOnDoubleClick"
        );
        assert_eq!(Action::from_macos_defaults(None, None), Action::Maximize);
        assert_eq!(
            Action::from_macos_defaults(Some("Other"), Some(false)),
            Action::Maximize
        );
    }
}
