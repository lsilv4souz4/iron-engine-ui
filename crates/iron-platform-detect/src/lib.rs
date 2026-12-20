//! # iron-platform-detect
//!
//! **Depends on:** `iron-platform` (platform contracts),
//! `iron-platform-windows` (Windows services, on Windows),
//! `iron-platform-macos` (macOS services, on macOS), `iron-platform-linux`
//! (Linux services, on Linux), `iron-platform-unix` (single-instance socket, on Linux and
//! macOS), `iron-platform-android` (Android services, on
//! Android), `iron-platform-ios` (iOS services, on iOS), `iron-platform-web`
//! (browser services, on wasm32).
//!
//! `detect()` is the **only** place in the workspace (outside the per-platform
//! crates, which `tests/single_cfg_point.rs` lists) with `cfg(target_os)`. It
//! chooses the implementation of the contracts of [`iron_platform`]:
//!
//! | Target | Implementation |
//! |---|---|
//! | Windows | `iron-platform-windows` (Win32, DXGI) |
//! | macOS | `iron-platform-macos` (preferences, GPU memory budget, clipboard, dialogs, URL, storage, window queries, CPU time and menu bar; the single-instance socket comes from `iron-platform-unix`; speech and browser history `Unsupported`) |
//! | `wasm32` | `iron-platform-web` (preferences, `localStorage`, clipboard and URL; the rest `Unsupported`) |
//! | Linux | `iron-platform-linux` (preferences with live notification and dialogs through the portal via `zbus`, clipboard, URL, storage and CPU time; the single-instance socket comes from `iron-platform-unix`; the rest `Unsupported`) |
//! | Android | `iron-platform-android` (preferences, system areas, clipboard, URL, storage and CPU time via JNI, speech through the app's Kotlin bridge; the rest `Unsupported`) |
//! | iOS and iPadOS | `iron-platform-ios` (preferences, safe areas, clipboard, URL, storage and CPU time via UIKit; the rest `Unsupported`) |
//! | others | `iron_platform::stubs` (`Unsupported`) |
//!
//! The rest of the engine receives a [`PlatformServices`] and never asks the system.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

#[cfg(feature = "accessibility")]
pub mod a11y;
pub mod alloc;

use iron_platform::{OsFamily, PlatformServices};
use std::sync::{Mutex, OnceLock};

/// System family the binary was compiled for.
pub fn detect_family() -> OsFamily {
    if cfg!(target_arch = "wasm32") {
        OsFamily::Web
    } else if cfg!(target_os = "windows") {
        OsFamily::Windows
    } else if cfg!(target_os = "macos") {
        OsFamily::MacOs
    } else if cfg!(target_os = "linux") {
        OsFamily::Linux
    } else if cfg!(target_os = "android") {
        OsFamily::Android
    } else if cfg!(target_os = "ios") {
        OsFamily::Ios
    } else {
        OsFamily::Other
    }
}

/// Fills `out` with cryptographically secure random bytes from the system:
/// `BCryptGenRandom` on Windows, `crypto.getRandomValues` in the browser and
/// `/dev/urandom` on every Unix-like system (Linux, macOS, iOS, Android). An
/// error, never weaker bytes, when the system has no such source. For
/// secrets (a session token), not for games.
///
/// Does not build the services bundle ([`shared`]), so it can run before
/// [`enable_dialog_automation`].
pub fn secure_random(out: &mut [u8]) -> iron_platform::PlatformResult<()> {
    #[cfg(target_os = "windows")]
    {
        iron_platform_windows::secure_random(out)
    }
    #[cfg(target_arch = "wasm32")]
    {
        iron_platform_web::secure_random(out)
    }
    #[cfg(not(any(target_os = "windows", target_arch = "wasm32")))]
    {
        iron_platform::random::fill_from_dev_urandom(out)
    }
}

/// The contents of a font file of the system without copying them, where that
/// is safe: the fonts of Windows itself. `None` means read the file.
pub fn map_system_font(
    path: &std::path::Path,
) -> Option<std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>> {
    #[cfg(target_os = "windows")]
    {
        Some(std::sync::Arc::new(iron_platform_windows::map_system_font(
            path,
        )?))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        None
    }
}

/// The bytes of `path` only when it is private to its owner, as
/// [`write_private_file`] leaves it: `Ok(None)` when there is no file, an
/// `PermissionDenied` error when somebody else may change it (another
/// account wrote it, or its access was widened). On Windows the DACL must be
/// the current user alone; on Linux and macOS no group or other access and
/// the same owner as its folder. Android and iOS keep app data private.
pub fn read_private_file(path: &std::path::Path) -> std::io::Result<Option<Vec<u8>>> {
    if !path.exists() {
        return Ok(None);
    }
    #[cfg(target_os = "windows")]
    {
        let private = iron_platform_windows::private_file_sddl();
        if private.is_none() || iron_platform_windows::file_access_sddl(path).ok() != private {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the file is not private to the current user",
            ));
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::MetadataExt as _;
        let meta = std::fs::metadata(path)?;
        let folder = path.parent().map(std::fs::metadata).transpose()?;
        let same_owner = folder.is_none_or(|f| f.uid() == meta.uid());
        if meta.mode() & 0o077 != 0 || !same_owner {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the file is not private to its owner",
            ));
        }
    }
    std::fs::read(path).map(Some)
}

/// Writes `bytes` to the file `path` (its folders are created), replacing
/// what was there. On Linux and macOS the file is created readable only by
/// its owner (mode 0600). On Windows the file gets a protected DACL with the
/// current user alone (nothing inherited from the data folder, which also
/// lets the administrators and the system in). Android and iOS keep app
/// data private to the app.
pub fn write_private_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        iron_platform_unix::write_private_file(path, bytes)
    }
    #[cfg(target_os = "windows")]
    {
        iron_platform_windows::write_private_file(path, bytes)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, bytes)
    }
}

/// Creates a new bundle of services for the current platform. Its dialogs
/// are the real ones: with the automation mode off nothing is loaded around
/// them and nothing in the process can answer them from outside. Whoever
/// builds the services by hand and wants automation mode (answers queued by
/// the MCP server or by a test) uses [`detect_with_scripted_dialogs`].
pub fn detect() -> PlatformServices {
    platform_services()
}

/// Like [`detect`], but in automation mode: the dialogs answer from
/// [`iron_platform::scripted_dialogs`] first (answers queued by automation
/// in production or by a test), then show the real ones. The caller asks for
/// it explicitly.
pub fn detect_with_scripted_dialogs() -> PlatformServices {
    let mut services = platform_services();
    services.dialogs = std::sync::Arc::new(iron_platform::scripted_dialogs::ScriptedDialogs::new(
        services.dialogs,
    ));
    services
}

/// Whether [`shared`] is (or will be) built in automation mode.
static SHARED_AUTOMATION: Mutex<bool> = Mutex::new(false);

/// Result of [`enable_dialog_automation`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogAutomation {
    /// The dialogs of [`shared`] answer from the scripted queue.
    Enabled,
    /// [`shared`] already exists without the mode, and it cannot change:
    /// the app has to restart with the automation mode on from the start.
    NeedsRestart,
}

/// Turns the automation mode of the dialogs of [`shared`] on: answers queued
/// by automation in production (MCP, even driven by a local AI model) or by
/// tests are taken by the native dialogs. It is a startup mode: call it
/// before the first [`shared`]. Later it returns
/// [`DialogAutomation::NeedsRestart`] and changes nothing. Calling it again
/// returns the same result.
pub fn enable_dialog_automation() -> DialogAutomation {
    let mut on = SHARED_AUTOMATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if SERVICES.get().is_some() {
        return if *on {
            DialogAutomation::Enabled
        } else {
            DialogAutomation::NeedsRestart
        };
    }
    *on = true;
    DialogAutomation::Enabled
}

fn platform_services() -> PlatformServices {
    #[cfg(target_os = "windows")]
    {
        iron_platform_windows::services()
    }
    #[cfg(target_os = "macos")]
    {
        iron_platform_macos::services()
    }
    #[cfg(target_os = "linux")]
    {
        iron_platform_linux::services()
    }
    #[cfg(target_os = "android")]
    {
        iron_platform_android::services()
    }
    #[cfg(target_os = "ios")]
    {
        iron_platform_ios::services()
    }
    #[cfg(target_arch = "wasm32")]
    {
        iron_platform_web::services()
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux",
        target_os = "android",
        target_os = "ios",
        target_arch = "wasm32"
    )))]
    {
        iron_platform::stubs::stub_services(detect_family())
    }
}

/// Tells the platform that something in the system may have changed (theme, text
/// scale, bars, rotation). Android and iOS do not notify native code of these
/// changes: the host calls this after window events, the preferences
/// subscriptions wake up and it rereads preferences and safe areas. On the other
/// platforms the system notifies on its own and this function does nothing.
pub fn notify_system_changed() {
    #[cfg(target_os = "android")]
    iron_platform_android::notify_system_changed();
    #[cfg(target_os = "ios")]
    iron_platform_ios::notify_system_changed();
}

static INSETS_BRIDGE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The app's own insets listener says the system bars or the soft
/// keyboard moved (on Android, an `OnApplyWindowInsetsListener` of the
/// activity, through JNI). The host rereads the system areas and the keyboard
/// at once. Android tells native code nothing when Back hides the keyboard
/// (the `NativeActivity` sends neither `ContentRectChanged` nor
/// `InsetsChanged`); without this call the host checks a keyboard that is up
/// every 250 ms. Once an app has called it, that check stops. Any thread.
pub fn notify_insets_changed() {
    INSETS_BRIDGE.store(true, std::sync::atomic::Ordering::Release);
    INSETS_PENDING.store(true, std::sync::atomic::Ordering::Release);
    notify_system_changed();
}

static INSETS_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Takes the mark left by [`notify_insets_changed`] since the last
/// call (the host rereads the areas and watches the keyboard). The host's
/// own [`notify_system_changed`] leaves none, so rereading cannot wake it
/// again in a loop.
pub fn take_insets_notice() -> bool {
    INSETS_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel)
}

/// The app reports inset changes itself ([`notify_insets_changed`]).
pub fn has_insets_bridge() -> bool {
    INSETS_BRIDGE.load(std::sync::atomic::Ordering::Acquire)
}

/// A new dictation recognizer of the current platform: WinRT
/// `Windows.Media.SpeechRecognition` on Windows, the app's Kotlin bridge on
/// Android, the browser's `SpeechRecognition` on the web. macOS, iOS, Linux
/// and the rest answer [`SpeechError::Unsupported`](iron_platform::SpeechError::Unsupported)
/// for now.
pub fn platform_speech_recognizer() -> Box<dyn iron_platform::SpeechRecognizer> {
    #[cfg(target_os = "windows")]
    {
        Box::new(iron_platform_windows::WindowsSpeechRecognizer::new())
    }
    #[cfg(target_os = "android")]
    {
        Box::new(iron_platform_android::AndroidSpeechRecognizer::new())
    }
    #[cfg(target_arch = "wasm32")]
    {
        Box::new(iron_platform_web::BrowserSpeechRecognizer::new())
    }
    #[cfg(not(any(target_os = "windows", target_os = "android", target_arch = "wasm32")))]
    {
        Box::new(iron_platform::speech::UnsupportedSpeechRecognizer)
    }
}

/// The single-instance channel between runs of the same app and
/// user: a named pipe on Windows, a Unix socket in the user's runtime folder
/// on Linux and macOS. The browser, Android and iOS (where links arrive
/// through the system's own events) answer
/// [`Unsupported`](iron_platform::PlatformError::Unsupported).
pub fn platform_instance_channel() -> std::sync::Arc<dyn iron_platform::InstanceChannel> {
    #[cfg(target_os = "windows")]
    {
        std::sync::Arc::new(iron_platform_windows::PipeInstanceChannel::new())
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        std::sync::Arc::new(iron_platform_unix::UnixSocketInstanceChannel::new())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        std::sync::Arc::new(
            iron_platform::incoming_url::UnsupportedInstanceChannel::new(detect_family().name()),
        )
    }
}

/// The session history of the page that runs the app: the
/// browser's History API on the web, and
/// [`UnsupportedBrowserHistory`](iron_platform::UnsupportedBrowserHistory)
/// everywhere else (a desktop or mobile app has no address bar). Call it
/// on the UI thread; each call returns a new handle to the same history.
pub fn platform_browser_history() -> std::rc::Rc<dyn iron_platform::BrowserHistory> {
    #[cfg(target_arch = "wasm32")]
    {
        std::rc::Rc::new(iron_platform_web::WebBrowserHistory::new())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::rc::Rc::new(iron_platform::UnsupportedBrowserHistory::new(
            detect_family().name(),
        ))
    }
}

/// Runs `f` with the dictation recognizer of the current (UI) thread.
/// The one the app installed with
/// [`set_speech_recognizer`](iron_platform::set_speech_recognizer) wins;
/// otherwise the [`platform_speech_recognizer`] is installed on first use.
/// A re-entrant call (from inside `f`) gets an unsupported recognizer.
pub fn with_speech_recognizer<R>(
    f: impl FnOnce(&mut dyn iron_platform::SpeechRecognizer) -> R,
) -> R {
    if !iron_platform::speech::has_speech_recognizer() {
        let _ = iron_platform::set_speech_recognizer(platform_speech_recognizer());
    }
    iron_platform::speech::with_installed_speech_recognizer(|recognizer| match recognizer {
        Some(recognizer) => f(recognizer),
        None => f(&mut iron_platform::speech::UnsupportedSpeechRecognizer),
    })
}

static SERVICES: OnceLock<PlatformServices> = OnceLock::new();

/// Single bundle of the process, created on the first call. Serves code that
/// does not receive injection (shortcuts, probes); the host prefers to receive its own.
pub fn shared() -> &'static PlatformServices {
    if let Some(services) = SERVICES.get() {
        return services;
    }
    // The lock orders the first build against `enable_dialog_automation`.
    let automation = SHARED_AUTOMATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    SERVICES.get_or_init(|| {
        if *automation {
            detect_with_scripted_dialogs()
        } else {
            detect()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_recognizer_follows_the_platform_unless_the_app_installs_one() {
        let _ = iron_platform::speech::take_speech_recognizer();
        // Windows, Android (with a bridge) and the browser have one; the
        // desktop test host is Windows or a stub platform.
        let supported = with_speech_recognizer(|r| r.is_supported());
        // On wasm32 it depends on the runner: a browser has one, Node has none.
        if !cfg!(target_arch = "wasm32") {
            assert_eq!(supported, cfg!(target_os = "windows"));
        }
        assert!(iron_platform::speech::has_speech_recognizer());
        let (mock, _) = iron_platform::speech::MockSpeechRecognizer::new();
        let _ = iron_platform::set_speech_recognizer(Box::new(mock.unsupported()));
        assert!(
            !with_speech_recognizer(|r| r.is_supported()),
            "the app's wins"
        );
        let nested = with_speech_recognizer(|_| with_speech_recognizer(|r| r.is_supported()));
        assert!(!nested, "re-entrant use gets the unsupported one");
        let _ = iron_platform::speech::take_speech_recognizer();
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "expects a browser window; the Node runner has no window.history"
    )]
    fn the_browser_history_exists_only_on_the_web() {
        let history = platform_browser_history();
        assert_eq!(history.is_supported(), cfg!(target_arch = "wasm32"));
        if !history.is_supported() {
            assert!(matches!(history.push("/a", ""), Err(e) if e.is_unsupported()));
        }
    }

    // Native only: on the web `pick_is_nonblocking` is always true, so it
    // tells nothing about who answers.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn production_dialogs_do_not_take_answers_from_the_public_queue() {
        use iron_platform::scripted_dialogs::{
            clear_dialog_answers, queue_dialog_answer, DialogAnswer,
        };
        // The answer queue is one process-wide static: tests that use it take this.
        static QUEUE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        clear_dialog_answers();
        let dialogs = detect().dialogs;
        let baseline = dialogs.pick_is_nonblocking();
        // A pick answer makes an automation bundle answer at once, without a window.
        queue_dialog_answer(DialogAnswer::Pick(vec![std::path::PathBuf::from("x")]));
        let with_queue = dialogs.pick_is_nonblocking();
        clear_dialog_answers();
        assert_eq!(with_queue, baseline, "detect() must not wrap the dialogs");
        // The explicit automation bundle does answer from the queue.
        let automated = detect_with_scripted_dialogs().dialogs;
        queue_dialog_answer(DialogAnswer::Pick(vec![std::path::PathBuf::from("x")]));
        let hooked = automated.pick_is_nonblocking();
        clear_dialog_answers();
        assert!(hooked, "the automation bundle takes queued answers");
    }

    #[test]
    fn detect_matches_the_compile_target() {
        let services = detect();
        assert_eq!(services.family, detect_family());
        assert_eq!(shared().family, services.family);
        if cfg!(target_os = "windows") {
            assert_eq!(services.family, OsFamily::Windows);
            assert!(services.memory.supports_gpu_budget());
        } else if cfg!(target_os = "macos") {
            // Metal: currentAllocatedSize / recommendedMaxWorkingSetSize.
            assert!(services.memory.supports_gpu_budget());
        } else {
            assert!(!services.memory.supports_gpu_budget());
        }
    }

    /// The source of secrets is the system's, and it does not
    /// repeat.
    #[test]
    fn secure_random_comes_from_the_system_and_does_not_repeat() {
        let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
        assert!(secure_random(&mut a).is_ok());
        assert!(secure_random(&mut b).is_ok());
        assert_ne!(a, b);
        assert_ne!(a, [0u8; 16]);
    }
}

/// Compiles and runs the crate README's Rust blocks as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
