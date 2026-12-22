//! Windows implementation of the `iron-platform` contracts. It only calls the
//! safe functions of the other modules; it contains no `unsafe` of its own,
//! except the message dialog (`MessageBoxW`), isolated and commented below.

use crate::{
    accent_color, apps_use_dark_theme, captured_window, clipboard_files, clipboard_html,
    clipboard_text, pointer_metrics, pointer_screen, process_cpu_time, reveal_in_explorer,
    set_clipboard_files, set_clipboard_text, set_clipboard_text_and_html, shell_open_url,
    show_file_dialog, show_pick_dialog, text_scale_factor, top_window_at, ui_preferences,
    ClipboardError, FileDialogKind, NativeFileDialog, VideoMemoryMonitor,
    WindowsPreferencesListener,
};
use iron_platform::{
    storage::DataDirStorage, Clipboard, ColorScheme, Feedback, FeedbackKind, FileDialogRequest,
    GpuAdapterId, GpuMemoryMonitor, MessageButtons, MessageLevel, MessageRequest, MessageResponse,
    NativeDialogs, NativeWindowHandle, NativeWindowQueries, OsFamily, OsMemoryBudget,
    OsVideoMemorySample, PickRequest, PickTarget, PlatformError, PlatformResult, PlatformServices,
    PointerMetrics, PreferencesSubscription, ProcessMetrics, SystemPreferences,
    SystemPreferencesProvider, UrlOpener, WakeFn, WindowCapabilities,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// All contracts over Win32/DXGI.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsPlatform;

/// Service bundle for the Windows host.
pub fn services() -> PlatformServices {
    let platform = Arc::new(WindowsPlatform);
    PlatformServices {
        family: OsFamily::Windows,
        preferences: platform.clone(),
        memory: platform.clone(),
        clipboard: platform.clone(),
        dialogs: platform.clone(),
        url: platform.clone(),
        storage: Arc::new(DataDirStorage::new(OsFamily::Windows)),
        window: platform.clone(),
        process: platform.clone(),
        menu: Arc::new(iron_platform::stubs::UnsupportedPlatform::new(
            OsFamily::Windows.name(),
        )),
        feedback: platform,
        motion: Arc::new(iron_platform::UnsupportedMotion::new(
            OsFamily::Windows.name(),
        )),
    }
}

impl SystemPreferencesProvider for WindowsPlatform {
    fn read(&self) -> PlatformResult<SystemPreferences> {
        let legacy = ui_preferences();
        Ok(SystemPreferences {
            color_scheme: apps_use_dark_theme().map(|dark| {
                if dark {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                }
            }),
            accent: accent_color(),
            reduced_motion: legacy.animations.map(|enabled| !enabled),
            high_contrast: legacy.high_contrast,
            transparency: legacy.transparency,
            text_scale: text_scale_factor(),
        })
    }

    fn subscribe(
        &self,
        window: NativeWindowHandle,
        wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>> {
        // An invalid window or another thread is bad input, not a failure
        // of the system; the listener is only installed on the window's thread.
        crate::caption::check_window_thread(window)?;
        WindowsPreferencesListener::install(window, wake)
            .map(|listener| Box::new(listener) as Box<dyn PreferencesSubscription>)
            .ok_or_else(|| {
                PlatformError::Failed("could not subscribe to system preferences".into())
            })
    }
}

impl PreferencesSubscription for WindowsPreferencesListener {}

impl GpuMemoryMonitor for VideoMemoryMonitor {
    fn sample(&self) -> PlatformResult<OsVideoMemorySample> {
        VideoMemoryMonitor::sample(self)
            .map(|sample| OsVideoMemorySample {
                adapter_luid: sample.adapter_luid,
                local_usage: sample.local_usage,
                local_budget: sample.local_budget,
                non_local_usage: sample.non_local_usage,
                non_local_budget: sample.non_local_budget,
            })
            .map_err(PlatformError::system)
    }
}

impl OsMemoryBudget for WindowsPlatform {
    fn supports_gpu_budget(&self) -> bool {
        true
    }

    fn open_gpu_monitor(&self, adapter: GpuAdapterId) -> PlatformResult<Box<dyn GpuMemoryMonitor>> {
        VideoMemoryMonitor::new(adapter.vendor, adapter.device)
            .map(|monitor| Box::new(monitor) as Box<dyn GpuMemoryMonitor>)
            .map_err(PlatformError::system)
    }
}

/// The platform error a clipboard failure becomes for the host: bad text is
/// `InvalidInput`; a busy clipboard and an OS failure keep the named
/// [`ClipboardError`] (`PlatformError::System`), so the app can tell
/// `ClipboardError::Busy` (try again later) from `ClipboardError::Os`.
fn clipboard_failure(error: ClipboardError) -> PlatformError {
    match error {
        ClipboardError::TextHasNul => PlatformError::InvalidInput(error.to_string()),
        ClipboardError::Busy | ClipboardError::Os(..) => PlatformError::system(error),
    }
}

impl Clipboard for WindowsPlatform {
    fn clipboard_platform(&self) -> &'static str {
        "windows"
    }

    fn get_text(&self) -> PlatformResult<String> {
        clipboard_text().map_err(clipboard_failure)
    }

    fn set_text(&self, text: &str) -> PlatformResult<()> {
        set_clipboard_text(text).map_err(clipboard_failure)
    }

    fn set_text_and_html(&self, text: &str, html: &str) -> PlatformResult<()> {
        set_clipboard_text_and_html(text, html).map_err(clipboard_failure)
    }

    fn supports_html(&self) -> bool {
        true
    }

    fn get_html(&self) -> PlatformResult<Option<String>> {
        clipboard_html().map_err(clipboard_failure)
    }

    fn supports_files(&self) -> bool {
        true
    }

    fn get_files(&self) -> PlatformResult<Vec<PathBuf>> {
        clipboard_files().map_err(clipboard_failure)
    }

    fn set_files(&self, paths: &[PathBuf]) -> PlatformResult<()> {
        set_clipboard_files(paths).map_err(clipboard_failure)
    }
}

fn native_request(request: &FileDialogRequest) -> NativeFileDialog {
    NativeFileDialog {
        title: request.title.clone(),
        folder: request.directory.clone(),
        file_name: request.file_name.clone(),
        filters: request.filters.clone(),
        owner: request.owner,
    }
}

impl NativeDialogs for WindowsPlatform {
    fn dialogs_platform(&self) -> &'static str {
        "windows"
    }

    fn open_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        show_file_dialog(FileDialogKind::Open, &native_request(request))
            .map_err(PlatformError::system)
    }

    fn save_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        show_file_dialog(FileDialogKind::Save, &native_request(request))
            .map_err(PlatformError::system)
    }

    fn message(&self, request: &MessageRequest) -> PlatformResult<MessageResponse> {
        show_message(request)
    }

    fn pick(&self, request: &PickRequest) -> PlatformResult<Vec<PathBuf>> {
        show_pick_dialog(
            &native_request(&request.dialog),
            request.target == PickTarget::Folders,
            request.multiple,
        )
        .map_err(PlatformError::system)
    }

    fn reveal_in_file_manager(&self, path: &std::path::Path) -> PlatformResult<()> {
        if path.as_os_str().is_empty() {
            return Err(PlatformError::InvalidInput("empty path".into()));
        }
        reveal_in_explorer(path).map_err(PlatformError::system)
    }
}

/// The system sound of `kind` (`MB_ICON*` of `MessageBeep`): only a warning
/// and an error have one. A click sound for every tap is not a Windows
/// convention.
pub(crate) fn system_sound(kind: FeedbackKind) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONWARNING};
    match kind {
        FeedbackKind::Warning => Some(MB_ICONWARNING),
        FeedbackKind::Error => Some(MB_ICONERROR),
        _ => None,
    }
}

/// Interface sounds through the user's sound scheme (`MessageBeep`, which
/// queues the sound and returns). Haptics stay `Unsupported`: a PC has no
/// general actuator.
impl Feedback for WindowsPlatform {
    fn feedback_platform(&self) -> &'static str {
        OsFamily::Windows.name()
    }

    fn supports_sounds(&self) -> bool {
        true
    }

    fn sound(&self, kind: FeedbackKind) -> PlatformResult<()> {
        let sound = system_sound(kind).ok_or_else(|| {
            PlatformError::unsupported("interface sound for this kind", OsFamily::Windows.name())
        })?;
        play_system_sound(sound)
    }
}

#[allow(unsafe_code)]
fn play_system_sound(sound: u32) -> PlatformResult<()> {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    // SAFETY: `MessageBeep` takes a plain flag, keeps no pointer and returns
    // after queuing the sound.
    if unsafe { MessageBeep(sound) } != 0 {
        Ok(())
    } else {
        Err(PlatformError::Failed("MessageBeep failed".into()))
    }
}

#[allow(unsafe_code)]
fn show_message(request: &MessageRequest) -> PlatformResult<MessageResponse> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDCANCEL, IDNO, IDOK, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING,
        MB_OK, MB_OKCANCEL, MB_YESNO,
    };
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let text = wide(&request.text);
    let title = wide(&request.title);
    let buttons = match request.buttons {
        MessageButtons::Ok => MB_OK,
        MessageButtons::OkCancel => MB_OKCANCEL,
        MessageButtons::YesNo => MB_YESNO,
    };
    let icon = match request.level {
        MessageLevel::Info => MB_ICONINFORMATION,
        MessageLevel::Warning => MB_ICONWARNING,
        MessageLevel::Error => MB_ICONERROR,
    };
    let owner = request.owner.unwrap_or(0) as windows_sys::Win32::Foundation::HWND;
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the
    // synchronous call; the owner is a borrowed handle (or null) that the OS
    // validates, and MessageBoxW keeps no pointer after returning.
    let code = unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), buttons | icon) };
    match code {
        IDOK => Ok(MessageResponse::Ok),
        IDCANCEL => Ok(MessageResponse::Cancel),
        IDYES => Ok(MessageResponse::Yes),
        IDNO => Ok(MessageResponse::No),
        other => Err(PlatformError::Failed(format!(
            "MessageBoxW returned {other}"
        ))),
    }
}

impl UrlOpener for WindowsPlatform {
    fn open_validated(&self, url: &str) -> PlatformResult<()> {
        shell_open_url(url)
            .map_err(|code| PlatformError::Failed(format!("ShellExecuteW returned {code}")))
    }
}

impl NativeWindowQueries for WindowsPlatform {
    fn window_platform(&self) -> &'static str {
        "windows"
    }

    fn capabilities(&self) -> WindowCapabilities {
        WindowCapabilities {
            pointer_position: true,
            window_at_point: true,
            mouse_capture: true,
            pointer_metrics: true,
            safe_area: false,
        }
    }

    fn pointer_screen(&self) -> Option<[i32; 2]> {
        pointer_screen()
    }

    fn top_window_at(&self, point: [i32; 2]) -> Option<NativeWindowHandle> {
        top_window_at(point)
    }

    fn captured_window(&self) -> Option<NativeWindowHandle> {
        captured_window()
    }

    fn pointer_metrics(&self) -> PlatformResult<PointerMetrics> {
        Ok(pointer_metrics())
    }

    fn set_window_material(
        &self,
        window: NativeWindowHandle,
        material: iron_platform::WindowMaterial,
        dark: bool,
    ) -> PlatformResult<()> {
        crate::material::set_window_material(window, material, dark)
    }

    fn input_event_age(&self) -> Option<std::time::Duration> {
        crate::timing::input_event_age()
    }

    fn refresh_timing(&self) -> Option<iron_platform::RefreshTiming> {
        crate::timing::refresh_timing()
    }

    fn thread_stack_reader(&self) -> Option<iron_platform::ThreadStackReader> {
        let stack = crate::stack::ThreadStack::of_current_thread()?;
        Some(std::sync::Arc::new(move || {
            stack.capture().map_err(crate::stack::StackError::reason)
        }))
    }

    fn set_capture_protection(
        &self,
        window: NativeWindowHandle,
        protected: bool,
    ) -> PlatformResult<()> {
        crate::set_capture_protection(window, protected)
    }

    fn capture_window(&self, window: NativeWindowHandle) -> PlatformResult<(u32, u32, Vec<u8>)> {
        crate::capture_window_rgba(window).map_err(iron_platform::PlatformError::system)
    }

    fn present_pixels(
        &self,
        window: NativeWindowHandle,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> PlatformResult<()> {
        crate::present_window_rgba(window, width, height, rgba)
            .map_err(iron_platform::PlatformError::system)
    }

    fn end_present_pixels(&self, window: NativeWindowHandle) -> PlatformResult<()> {
        crate::end_present_window(window).map_err(iron_platform::PlatformError::system)
    }

    fn request_attention(&self, window: NativeWindowHandle) -> PlatformResult<()> {
        crate::request_attention(window)
    }

    fn set_title_bar_regions(
        &self,
        window: NativeWindowHandle,
        regions: iron_platform::TitleBarRegions,
        on_hover: iron_platform::TitleBarHoverFn,
    ) -> PlatformResult<()> {
        crate::set_title_bar_regions(window, regions, on_hover)
    }
}

impl ProcessMetrics for WindowsPlatform {
    fn process_platform(&self) -> &'static str {
        "windows"
    }

    fn cpu_time(&self) -> Option<Duration> {
        process_cpu_time()
    }
    fn resident_bytes(&self) -> Option<u64> {
        crate::process::process_resident_bytes()
    }
    fn sample(&self) -> iron_platform::ProcessSample {
        crate::process::sample()
    }
    fn core_kind(&self) -> Option<iron_platform::CoreKind> {
        crate::process::core_kind()
    }
    fn gpu_usage(&self) -> Option<iron_platform::GpuProcessUsage> {
        crate::gpu_usage::gpu_usage()
    }
    fn watch_low_memory(&self, notice: iron_platform::WakeFn) -> PlatformResult<()> {
        if crate::low_memory::watch(notice) {
            Ok(())
        } else {
            Err(iron_platform::PlatformError::Failed(
                "CreateMemoryResourceNotification".into(),
            ))
        }
    }
    fn thread_stack_bytes(&self) -> Option<u64> {
        crate::process::thread_stack_bytes()
    }
    fn trim_working_set(&self) -> PlatformResult<()> {
        if crate::process::trim_working_set() {
            Ok(())
        } else {
            Err(iron_platform::PlatformError::Failed(
                "SetProcessWorkingSetSizeEx".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_read_is_harmless_and_observable() -> PlatformResult<()> {
        let preferences = services().preferences.read()?;
        eprintln!("Windows system preferences: {preferences:?}");
        if let Some(scale) = preferences.text_scale {
            assert!((1.0..=4.0).contains(&scale));
        }
        Ok(())
    }

    #[test]
    fn subscribing_to_an_invalid_window_fails_cleanly() {
        let services = services();
        assert!(services.preferences.subscribe(0, Arc::new(|| {})).is_err());
    }

    /// An invalid window is bad input, not a system failure.
    #[test]
    fn subscribing_to_an_invalid_window_is_invalid_input() {
        let services = services();
        assert!(matches!(
            services.preferences.subscribe(0, Arc::new(|| {})),
            Err(PlatformError::InvalidInput(_))
        ));
    }

    /// A busy clipboard reaches the host as the named `ClipboardError::Busy`
    /// (try again later), not as a text.
    #[test]
    fn a_busy_clipboard_keeps_its_named_error() {
        let error = clipboard_failure(ClipboardError::Busy);
        assert_eq!(error.code(), "system");
        assert_eq!(
            error.downcast_ref::<ClipboardError>(),
            Some(&ClipboardError::Busy)
        );
    }

    /// The named Windows errors cross the service boundary whole: the app
    /// matches `WindowPresentError` through `PlatformError::downcast_ref` and
    /// the `source()` chain, not by comparing text (R84 audit 2, finding 4).
    #[test]
    fn a_named_windows_error_survives_the_service_boundary() {
        use crate::{WindowCaptureError, WindowPresentError};
        use std::error::Error as _;
        let window = services().window;
        let error = window.present_pixels(0, 1, 1, &[0; 4]).err();
        assert_eq!(
            error
                .as_ref()
                .and_then(PlatformError::downcast_ref::<WindowPresentError>),
            Some(&WindowPresentError::NullWindow)
        );
        let source = error
            .as_ref()
            .and_then(|e| e.source())
            .and_then(|s| s.downcast_ref::<WindowPresentError>());
        assert_eq!(source, Some(&WindowPresentError::NullWindow));
        let capture = window.capture_window(0).err();
        assert!(
            matches!(
                capture
                    .as_ref()
                    .and_then(PlatformError::downcast_ref::<WindowCaptureError>),
                Some(WindowCaptureError::NullWindow)
            ),
            "{capture:?}"
        );
    }

    /// Text the clipboard cannot keep whole is bad input.
    #[test]
    fn text_the_clipboard_cannot_keep_whole_is_invalid_input() {
        let error = clipboard_failure(ClipboardError::TextHasNul);
        assert!(matches!(error, PlatformError::InvalidInput(_)), "{error:?}");
    }

    #[test]
    fn open_url_validates_before_the_shell_is_reached() {
        let services = services();
        for forbidden in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "https://user:pw@example.com",
            "",
        ] {
            assert!(
                matches!(
                    services.url.open_url(forbidden),
                    Err(PlatformError::InvalidInput(_))
                ),
                "{forbidden:?}"
            );
        }
    }

    #[test]
    fn window_queries_and_process_metrics_work_without_side_effects() {
        let services = services();
        assert!(services.window.capabilities().supports_native_panel_drag());
        assert!(services
            .window
            .pointer_metrics()
            .is_ok_and(|m| m.drag_threshold_dp >= 1.0));
        assert!(services.process.cpu_time().is_some());
        assert!(services.memory.supports_gpu_budget());
        assert!(services
            .memory
            .open_gpu_monitor(GpuAdapterId {
                vendor: 0,
                device: 0
            })
            .is_err());
    }

    #[test]
    fn storage_resolves_under_local_app_data() -> PlatformResult<()> {
        let services = services();
        assert!(services.storage.open("../x").is_err());
        // Only opens (no directory is created until the first write).
        let _ = services.storage.open("iron-platform-windows-test")?;
        Ok(())
    }
}
