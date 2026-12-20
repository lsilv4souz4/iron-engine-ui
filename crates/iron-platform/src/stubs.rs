//! Honest stubs: everything returns [`PlatformError::Unsupported`] (or `None`
//! on optional queries). They serve the systems that have no crate of their
//! own (the detect crate's `Other`) until there is a real implementation.
//! Nothing fakes success.
//!
//! The only exception is file storage: `stub_services` gives macOS, Linux and
//! other systems plain `std::fs` over the user's data directory, which does
//! not depend on the OS.

use crate::{
    storage::DataDirStorage, Clipboard, Feedback, FileDialogRequest, GpuAdapterId,
    GpuMemoryMonitor, MenuActionFn, MessageRequest, MessageResponse, NativeDialogs, NativeMenu,
    NativeMenuBar, NativeWindowHandle, NativeWindowQueries, OsFamily, OsMemoryBudget,
    PlatformError, PlatformResult, PlatformServices, PointerMetrics, PreferencesSubscription,
    ProcessMetrics, StorageProvider, SystemPreferences, SystemPreferencesProvider, UrlOpener,
    WakeFn, WindowCapabilities,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// "Unsupported" implementation of all the contracts of a platform.
#[derive(Debug, Clone, Copy)]
pub struct UnsupportedPlatform {
    platform: &'static str,
}

impl UnsupportedPlatform {
    /// Creates the stub for the platform named `platform`.
    pub const fn new(platform: &'static str) -> Self {
        Self { platform }
    }

    /// Name of the platform used in `Unsupported` errors.
    pub fn platform(&self) -> &'static str {
        self.platform
    }

    fn error(&self, feature: &'static str) -> PlatformError {
        PlatformError::unsupported(feature, self.platform)
    }
}

impl SystemPreferencesProvider for UnsupportedPlatform {
    fn read(&self) -> PlatformResult<SystemPreferences> {
        Err(self.error("system preferences"))
    }

    fn subscribe(
        &self,
        _window: NativeWindowHandle,
        _wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>> {
        Err(self.error("preferences change notification"))
    }
}

impl OsMemoryBudget for UnsupportedPlatform {
    fn supports_gpu_budget(&self) -> bool {
        false
    }

    fn open_gpu_monitor(
        &self,
        _adapter: GpuAdapterId,
    ) -> PlatformResult<Box<dyn GpuMemoryMonitor>> {
        Err(self.error("OS video memory budget"))
    }
}

impl Clipboard for UnsupportedPlatform {
    // The platform name for the trait's default methods: the only override
    // this stub needs for them.
    fn clipboard_platform(&self) -> &'static str {
        self.platform
    }

    fn get_text(&self) -> PlatformResult<String> {
        Err(self.error("clipboard"))
    }

    fn set_text(&self, _text: &str) -> PlatformResult<()> {
        Err(self.error("clipboard"))
    }
}

impl NativeDialogs for UnsupportedPlatform {
    // The platform name for the trait's default methods: the only override
    // this stub needs for them.
    fn dialogs_platform(&self) -> &'static str {
        self.platform
    }

    fn open_file(&self, _request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        Err(self.error("open file dialog"))
    }

    fn save_file(&self, _request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        Err(self.error("save file dialog"))
    }

    fn message(&self, _request: &MessageRequest) -> PlatformResult<MessageResponse> {
        Err(self.error("message dialog"))
    }
}

impl UrlOpener for UnsupportedPlatform {
    /// `open_url` validates first: a forbidden URL stays `InvalidInput`, not `Unsupported`.
    fn open_validated(&self, _url: &str) -> PlatformResult<()> {
        Err(self.error("open URL"))
    }
}

impl StorageProvider for UnsupportedPlatform {
    fn open(&self, _application: &str) -> PlatformResult<Arc<dyn crate::KeyValueStorage>> {
        Err(self.error("armazenamento"))
    }
}

impl NativeWindowQueries for UnsupportedPlatform {
    // The platform name for the trait's default methods: the only override
    // this stub needs for them.
    fn window_platform(&self) -> &'static str {
        self.platform
    }

    fn capabilities(&self) -> WindowCapabilities {
        WindowCapabilities::default()
    }

    fn pointer_screen(&self) -> Option<[i32; 2]> {
        None
    }

    fn top_window_at(&self, _point: [i32; 2]) -> Option<NativeWindowHandle> {
        None
    }

    fn captured_window(&self) -> Option<NativeWindowHandle> {
        None
    }

    fn pointer_metrics(&self) -> PlatformResult<PointerMetrics> {
        Err(self.error("pointer metrics"))
    }
}

impl ProcessMetrics for UnsupportedPlatform {
    // The platform name for the trait's default methods: the only override
    // this stub needs for them.
    fn process_platform(&self) -> &'static str {
        self.platform
    }

    fn cpu_time(&self) -> Option<Duration> {
        None
    }
}

impl NativeMenuBar for UnsupportedPlatform {
    fn is_supported(&self) -> bool {
        false
    }

    fn install(&self, _menus: &[NativeMenu], _on_action: MenuActionFn) -> PlatformResult<()> {
        Err(self.error("menu bar"))
    }

    fn clear(&self) -> PlatformResult<()> {
        Err(self.error("menu bar"))
    }
}

impl Feedback for UnsupportedPlatform {
    // The platform name for the trait's default methods, which answer
    // `Unsupported` for both channels.
    fn feedback_platform(&self) -> &'static str {
        self.platform
    }
}

impl crate::MotionSensor for UnsupportedPlatform {
    fn watch_gravity(
        &self,
        _wake: crate::WakeFn,
    ) -> PlatformResult<Box<dyn crate::MotionReadings>> {
        Err(self.error("motion sensors"))
    }
}

/// "Unsupported" services for `family`. On macOS, Linux and the other
/// families with a user data root, storage uses that directory (it is just
/// `std::fs`); on the web it is `Unsupported`.
pub fn stub_services(family: OsFamily) -> PlatformServices {
    let stub = Arc::new(UnsupportedPlatform::new(family.name()));
    let storage: Arc<dyn StorageProvider> = match family {
        OsFamily::MacOs | OsFamily::Linux | OsFamily::Other => {
            Arc::new(DataDirStorage::new(family))
        }
        _ => stub.clone(),
    };
    PlatformServices {
        family,
        preferences: stub.clone(),
        memory: stub.clone(),
        clipboard: stub.clone(),
        dialogs: stub.clone(),
        url: stub.clone(),
        storage,
        window: stub.clone(),
        process: stub.clone(),
        menu: stub.clone(),
        feedback: stub.clone(),
        motion: stub,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_contract_answers_unsupported_honestly() {
        for family in [
            OsFamily::MacOs,
            OsFamily::Linux,
            OsFamily::Web,
            OsFamily::Other,
        ] {
            let services = stub_services(family);
            let unsupported = |result: PlatformResult<()>| matches!(result, Err(PlatformError::Unsupported { platform, .. }) if platform == family.name());
            assert!(unsupported(services.preferences.read().map(drop)));
            assert!(unsupported(
                services.preferences.subscribe(1, Arc::new(|| {})).map(drop)
            ));
            assert!(!services.memory.supports_gpu_budget());
            assert!(unsupported(
                services
                    .memory
                    .open_gpu_monitor(GpuAdapterId {
                        vendor: 1,
                        device: 2
                    })
                    .map(drop)
            ));
            assert!(unsupported(services.clipboard.get_text().map(drop)));
            assert!(unsupported(services.clipboard.set_text("x")));
            let request = FileDialogRequest::default();
            assert!(unsupported(services.dialogs.open_file(&request).map(drop)));
            assert!(unsupported(services.dialogs.save_file(&request).map(drop)));
            assert!(unsupported(
                services
                    .dialogs
                    .message(&MessageRequest::default())
                    .map(drop)
            ));
            assert!(unsupported(services.url.open_url("https://example.com")));
            assert!(unsupported(services.window.pointer_metrics().map(drop)));
            assert_eq!(
                services.window.capabilities(),
                WindowCapabilities::default()
            );
            assert_eq!(services.window.pointer_screen(), None);
            assert_eq!(services.window.top_window_at([0, 0]), None);
            assert_eq!(services.window.captured_window(), None);
            assert_eq!(services.process.cpu_time(), None);
            assert!(!services.feedback.is_supported());
            assert!(unsupported(
                services.feedback.haptic(crate::FeedbackKind::Tap)
            ));
            assert!(unsupported(
                services.feedback.sound(crate::FeedbackKind::Error)
            ));
        }
    }

    #[test]
    fn every_default_error_of_the_stub_names_the_stub_platform() {
        use crate::browser_history::{BrowserHistory, UnsupportedBrowserHistory};
        use crate::{PickRequest, ScreenOrientation, TitleBarRegions};
        use std::path::Path;
        let stub = UnsupportedPlatform::new("Probe");
        let window = 1;
        let checks: Vec<(&str, PlatformResult<()>)> = vec![
            (
                "set_capture_protection",
                stub.set_capture_protection(window, true),
            ),
            ("capture_window", stub.capture_window(window).map(drop)),
            ("present_pixels", stub.present_pixels(window, 1, 1, &[0; 4])),
            ("request_attention", stub.request_attention(window)),
            ("safe_area", stub.safe_area(window).map(drop)),
            ("keyboard_inset", stub.keyboard_inset(window).map(drop)),
            ("view_in_window", stub.view_in_window(window).map(drop)),
            ("post_screen_changed", stub.post_screen_changed()),
            ("app_activity", stub.app_activity(window).map(drop)),
            (
                "request_screen_orientation",
                stub.request_screen_orientation(window, ScreenOrientation::Landscape),
            ),
            ("text_input_hints", stub.set_text_input_hints(window, None)),
            (
                "set_title_bar_regions",
                stub.set_title_bar_regions(
                    window,
                    TitleBarRegions::default(),
                    std::sync::Arc::new(|_| {}),
                ),
            ),
            (
                "title_bar_double_click_action",
                stub.title_bar_double_click_action().map(drop),
            ),
            ("trim_working_set", stub.trim_working_set()),
            (
                "watch_low_memory",
                stub.watch_low_memory(std::sync::Arc::new(|| {})),
            ),
            ("get_html", stub.get_html().map(drop)),
            ("get_files", stub.get_files().map(drop)),
            ("set_files", stub.set_files(&[])),
            ("download_text", stub.download_text("a", "text/plain", "x")),
            (
                "download_bytes",
                stub.download_bytes("a", "text/plain", &[]),
            ),
            ("pick", stub.pick(&PickRequest::default()).map(drop)),
            (
                "reveal_in_file_manager",
                stub.reveal_in_file_manager(Path::new("x")),
            ),
            (
                "browser history assign",
                UnsupportedBrowserHistory::new("Probe").assign("https://example.com"),
            ),
        ];
        for (name, result) in checks {
            let error = result.err();
            assert!(
                matches!(&error, Some(PlatformError::Unsupported { platform, .. }) if *platform == "Probe"),
                "{name} does not name the stub platform: {error:?}"
            );
        }
    }

    /// A trait with only its required methods and an overridden platform
    /// name: a default method, whichever it is, must carry that name.
    #[test]
    fn a_minimal_implementation_names_itself_in_every_default_error() {
        use crate::{PickRequest, WindowCapabilities};
        struct Minimal;
        impl Clipboard for Minimal {
            fn clipboard_platform(&self) -> &'static str {
                "Minimal"
            }
            fn get_text(&self) -> PlatformResult<String> {
                Ok(String::new())
            }
            fn set_text(&self, _text: &str) -> PlatformResult<()> {
                Ok(())
            }
        }
        impl NativeDialogs for Minimal {
            fn dialogs_platform(&self) -> &'static str {
                "Minimal"
            }
            fn open_file(&self, _r: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
                Ok(None)
            }
            fn save_file(&self, _r: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
                Ok(None)
            }
            fn message(&self, _r: &MessageRequest) -> PlatformResult<MessageResponse> {
                Err(PlatformError::unsupported("message", "Minimal"))
            }
        }
        impl ProcessMetrics for Minimal {
            fn process_platform(&self) -> &'static str {
                "Minimal"
            }
            fn cpu_time(&self) -> Option<Duration> {
                None
            }
        }
        impl NativeWindowQueries for Minimal {
            fn window_platform(&self) -> &'static str {
                "Minimal"
            }
            fn capabilities(&self) -> WindowCapabilities {
                WindowCapabilities::default()
            }
            fn pointer_screen(&self) -> Option<[i32; 2]> {
                None
            }
            fn top_window_at(&self, _point: [i32; 2]) -> Option<NativeWindowHandle> {
                None
            }
            fn captured_window(&self) -> Option<NativeWindowHandle> {
                None
            }
            fn pointer_metrics(&self) -> PlatformResult<PointerMetrics> {
                Err(PlatformError::unsupported("pointer", "Minimal"))
            }
        }
        let named = |result: PlatformResult<()>| matches!(result, Err(PlatformError::Unsupported { platform, .. }) if platform == "Minimal");
        assert!(named(Clipboard::get_files(&Minimal).map(drop)));
        assert!(named(NativeDialogs::download_text(&Minimal, "a", "t", "x")));
        let folders = PickRequest {
            target: crate::PickTarget::Folders,
            ..PickRequest::default()
        };
        assert!(named(NativeDialogs::pick(&Minimal, &folders).map(drop)));
        assert!(named(NativeWindowQueries::request_attention(&Minimal, 1)));
        assert!(named(ProcessMetrics::trim_working_set(&Minimal)));
        // Without the override the name is the neutral one, never a real system.
        struct Unnamed;
        impl Clipboard for Unnamed {
            fn get_text(&self) -> PlatformResult<String> {
                Ok(String::new())
            }
            fn set_text(&self, _text: &str) -> PlatformResult<()> {
                Ok(())
            }
        }
        assert!(matches!(
            Unnamed.get_html(),
            Err(PlatformError::Unsupported {
                platform: "this platform",
                ..
            })
        ));
    }

    /// A default method written later must take the name from the trait
    /// method too: no `unsupported(..)` in these files may pass a literal.
    #[test]
    fn default_errors_never_pass_a_literal_platform_name() {
        let sources = [
            ("window.rs", include_str!("window.rs")),
            ("clipboard.rs", include_str!("clipboard.rs")),
            ("dialogs.rs", include_str!("dialogs.rs")),
            ("browser_history.rs", include_str!("browser_history.rs")),
        ];
        for (file, text) in sources {
            let production = text.split("#[cfg(test)]").next().unwrap_or(text);
            for call in production.split("unsupported(").skip(1) {
                let args = call.split(';').next().unwrap_or(call);
                let args = args
                    .split(
                        "
    }",
                    )
                    .next()
                    .unwrap_or(args);
                assert!(
                    args.contains("_platform()") || args.contains("self.platform"),
                    "{file}: a default error does not use the trait's platform name: {args}"
                );
            }
        }
    }

    #[test]
    fn stub_still_rejects_forbidden_urls_as_invalid_input() {
        let services = stub_services(OsFamily::Linux);
        assert!(matches!(
            services.url.open_url("file:///etc/passwd"),
            Err(PlatformError::InvalidInput(_))
        ));
    }

    #[test]
    fn web_has_no_storage_and_other_storage_follows_its_user_data_root() {
        assert!(stub_services(OsFamily::Web)
            .storage
            .open("app")
            .is_err_and(|e| e.is_unsupported()));
        // `Other` has a user data root (XDG or HOME), so its storage must
        // open exactly when that root exists; the environment decides both.
        let root = OsFamily::Other.user_data_root(&|name| std::env::var_os(name));
        let opened = stub_services(OsFamily::Other).storage.open("app");
        assert_eq!(
            root.is_some(),
            opened.is_ok(),
            "storage of `Other` disagrees with user_data_root"
        );
    }
}
