//! Native window queries: global pointer, window under a point,
//! "capture" and pointer metrics, which enable native dragging of
//! panels; screen-capture protection and attention request.

use crate::MacPlatform;
use iron_platform::{
    NativeWindowHandle, NativeWindowQueries, PlatformResult, PointerMetrics, WindowCapabilities,
};

impl NativeWindowQueries for MacPlatform {
    fn window_platform(&self) -> &'static str {
        "macos"
    }

    fn capabilities(&self) -> WindowCapabilities {
        let native = cfg!(target_os = "macos");
        WindowCapabilities {
            pointer_position: native,
            window_at_point: native,
            mouse_capture: native,
            pointer_metrics: native,
            safe_area: false,
        }
    }

    fn pointer_screen(&self) -> Option<[i32; 2]> {
        #[cfg(target_os = "macos")]
        {
            crate::native::window::pointer_screen()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    fn top_window_at(&self, point: [i32; 2]) -> Option<NativeWindowHandle> {
        #[cfg(target_os = "macos")]
        {
            crate::native::window::top_window_at(point)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = point;
            None
        }
    }

    fn captured_window(&self) -> Option<NativeWindowHandle> {
        #[cfg(target_os = "macos")]
        {
            crate::native::window::captured_window()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    fn set_window_material(
        &self,
        window: NativeWindowHandle,
        material: iron_platform::WindowMaterial,
        dark: bool,
    ) -> PlatformResult<()> {
        #[cfg(target_os = "macos")]
        {
            crate::native::window::set_window_material(window, material, dark)
                .map_err(|why| iron_platform::PlatformError::Failed(why.to_owned()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, material, dark);
            Err(iron_platform::PlatformError::unsupported(
                "window_material",
                "macos",
            ))
        }
    }

    fn set_capture_protection(
        &self,
        window: NativeWindowHandle,
        protected: bool,
    ) -> PlatformResult<()> {
        #[cfg(target_os = "macos")]
        {
            crate::native::window::set_capture_protection(window, protected)
                .map_err(|why| iron_platform::PlatformError::Failed(why.to_owned()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, protected);
            Err(iron_platform::PlatformError::unsupported(
                "capture_protection",
                "macos",
            ))
        }
    }

    fn request_attention(&self, window: NativeWindowHandle) -> PlatformResult<()> {
        #[cfg(target_os = "macos")]
        {
            crate::native::window::request_attention(window)
                .map_err(|why| iron_platform::PlatformError::Failed(why.to_owned()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            Err(iron_platform::PlatformError::unsupported(
                "request_attention",
                "macos",
            ))
        }
    }

    fn pointer_metrics(&self) -> PlatformResult<PointerMetrics> {
        #[cfg(target_os = "macos")]
        {
            Ok(crate::native::window::pointer_metrics())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(iron_platform::PlatformError::unsupported(
                "pointer metrics",
                "macos",
            ))
        }
    }

    fn title_bar_double_click_action(
        &self,
    ) -> PlatformResult<iron_platform::TitleBarDoubleClickAction> {
        #[cfg(target_os = "macos")]
        {
            Ok(crate::native::prefs::title_bar_double_click_action())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(iron_platform::PlatformError::unsupported(
                "title_bar_double_click_action",
                "macos",
            ))
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn capabilities_enable_native_panel_drag() {
        assert!(MacPlatform.capabilities().supports_native_panel_drag());
    }

    #[test]
    fn pointer_metrics_come_from_the_user_settings() {
        let metrics = MacPlatform.pointer_metrics();
        assert!(metrics.is_ok_and(|m| m.double_click > std::time::Duration::ZERO));
    }

    #[test]
    fn ui_queries_answer_none_off_the_main_thread() {
        // libtest runs off the main thread; AppKit is not queried.
        assert_eq!(MacPlatform.pointer_screen(), None);
        assert_eq!(MacPlatform.top_window_at([0, 0]), None);
        assert_eq!(MacPlatform.captured_window(), None);
        assert!(MacPlatform.set_capture_protection(1, true).is_err());
        assert!(MacPlatform.request_attention(1).is_err());
    }
}
