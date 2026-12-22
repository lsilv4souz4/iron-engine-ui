//! Safe wrappers over the Win32 calls the UI needs: native window queries,
//! clipboard text, file dialogs and opening validated URLs. Returned window
//! handles are borrowed numeric identities, never owning resources. The UI
//! crate retains `forbid(unsafe_code)`; FFI is isolated in this crate.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-platform` (the contracts it implements) and `iron-engine-runtime` (the conductor creates its threads).
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod windows {
    use windows_sys::Win32::{
        Foundation::POINT,
        UI::{
            Input::KeyboardAndMouse::GetCapture,
            WindowsAndMessaging::{GetAncestor, GetCursorPos, WindowFromPoint, GA_ROOT},
        },
    };
    /// Current screen position in physical pixels, including negative monitors.
    pub fn pointer_screen() -> Option<[i32; 2]> {
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: initialized POINT is writable for the synchronous call.
        (unsafe { GetCursorPos(&mut point) } != 0).then_some([point.x, point.y])
    }
    /// Topmost root window at a physical screen point, respecting foreign apps.
    pub fn top_window_at(point: [i32; 2]) -> Option<isize> {
        // SAFETY: read-only OS queries, no dereference/ownership of the result.
        let handle = unsafe {
            GetAncestor(
                WindowFromPoint(POINT {
                    x: point[0],
                    y: point[1],
                }),
                GA_ROOT,
            )
        } as isize;
        (handle != 0).then_some(handle)
    }
    /// Excludes `window` from screen capture and recording
    /// (`WDA_EXCLUDEFROMCAPTURE`, Windows 10 2004+; older systems fall back
    /// to `WDA_MONITOR`, which shows the window black) or includes it again.
    pub fn set_capture_protection(
        window: isize,
        protected: bool,
    ) -> iron_platform::PlatformResult<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR, WDA_NONE,
        };
        if window == 0 {
            return Err(iron_platform::PlatformError::InvalidInput(
                "null window handle".to_owned(),
            ));
        }
        let hwnd = window as windows_sys::Win32::Foundation::HWND;
        let affinity = if protected {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        // SAFETY: `hwnd` is a window of this process borrowed from the host;
        // the call only changes its display affinity and fails cleanly for
        // an invalid handle.
        if unsafe { SetWindowDisplayAffinity(hwnd, affinity) } != 0 {
            return Ok(());
        }
        // SAFETY: same window, older-system fallback.
        if protected && unsafe { SetWindowDisplayAffinity(hwnd, WDA_MONITOR) } != 0 {
            return Ok(());
        }
        Err(iron_platform::PlatformError::Failed(
            "SetWindowDisplayAffinity".to_owned(),
        ))
    }
    /// Flashes the taskbar button of `window` until it comes to the
    /// foreground (`FlashWindowEx` with `FLASHW_TRAY | FLASHW_TIMERNOFG`).
    /// Nothing happens if the window already is in the foreground.
    pub fn request_attention(window: isize) -> iron_platform::PlatformResult<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FlashWindowEx, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY,
        };
        if window == 0 {
            return Err(iron_platform::PlatformError::InvalidInput(
                "null window handle".to_owned(),
            ));
        }
        let info = FLASHWINFO {
            cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
            hwnd: window as windows_sys::Win32::Foundation::HWND,
            dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
            uCount: 0,
            dwTimeout: 0,
        };
        // SAFETY: `info` is a fully initialised FLASHWINFO on the stack that
        // outlives the call; `hwnd` is a window of this process borrowed from
        // the host. The return value is the previous flash state, not an
        // error, so it is ignored.
        unsafe { FlashWindowEx(&info) };
        Ok(())
    }
    /// Mouse capture owned by the calling thread, if any.
    pub fn captured_window() -> Option<isize> {
        // SAFETY: read-only OS query; the borrowed HWND is never freed here.
        let handle = unsafe { GetCapture() } as isize;
        (handle != 0).then_some(handle)
    }
}
#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod video_memory;
#[cfg(target_os = "windows")]
pub use video_memory::{VideoMemoryError, VideoMemoryMonitor, VideoMemorySample};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod preferences;
#[cfg(target_os = "windows")]
pub use preferences::{
    accent_color, apps_use_dark_theme, text_scale_factor, ui_preferences,
    WindowsPreferencesListener, WindowsUiPreferences,
};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod gpu_usage;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod low_memory;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod process;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod stack;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod timing;
#[cfg(target_os = "windows")]
pub use process::process_cpu_time;
#[cfg(target_os = "windows")]
pub use stack::ThreadStack;

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod random;
#[cfg(target_os = "windows")]
pub use random::secure_random;

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod pointer;
#[cfg(target_os = "windows")]
pub use pointer::{pointer_metrics, PointerMetrics};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod clipboard;
#[cfg(target_os = "windows")]
pub use clipboard::{
    cf_html_fragment, cf_html_payload, clipboard_files, clipboard_html, clipboard_text,
    hdrop_payload, set_clipboard_files, set_clipboard_text, set_clipboard_text_and_html,
    ClipboardError,
};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod shell;
#[cfg(target_os = "windows")]
pub use shell::shell_open_url;

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod dialogs;
#[cfg(target_os = "windows")]
pub use dialogs::{
    reveal_in_explorer, show_file_dialog, show_pick_dialog, FileDialogError, FileDialogKind,
    NativeFileDialog, ShellRevealError,
};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod capture;
#[cfg(target_os = "windows")]
pub use capture::{capture_window_rgba, WindowCaptureError};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod present;
#[cfg(target_os = "windows")]
pub use present::{end_present_window, present_window_rgba, WindowPresentError};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod caption;
#[cfg(target_os = "windows")]
pub use caption::set_title_bar_regions;

#[cfg(target_os = "windows")]
mod services;
#[cfg(target_os = "windows")]
pub use services::{services, WindowsPlatform};

// The event mapping is pure and tested on every target.
pub mod speech_map;

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod speech;

// Microphone level of a dictation session (WASAPI shared capture).
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod mic_meter;
#[cfg(target_os = "windows")]
pub use speech::WindowsSpeechRecognizer;

// The app's own URL scheme in HKCU (data on every target, writes on
// Windows only) and the single-instance named pipe.
pub mod url_scheme;
#[cfg(target_os = "windows")]
pub use url_scheme::{register_url_scheme, unregister_url_scheme};

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod instance;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod material;
#[cfg(target_os = "windows")]
pub use instance::PipeInstanceChannel;

// A system font read without copying it.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod font_file;
#[cfg(target_os = "windows")]
pub use font_file::{map_system_font, MappedFont};

// A file only its owner may open (the MCP session token).
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod private_file;
#[cfg(target_os = "windows")]
pub use private_file::{file_access_sddl, private_file_sddl, write_private_file};
