//! System pointer metrics, so gestures match the user's OS settings.
use std::time::Duration;
use windows_sys::Win32::UI::{
    HiDpi::GetSystemMetricsForDpi,
    Input::KeyboardAndMouse::GetDoubleClickTime,
    WindowsAndMessaging::{SM_CXDOUBLECLK, SM_CXDRAG, SM_CYDRAG},
};

/// Double-click interval and drag/double-click slop, in logical units (dp).
pub use iron_platform::PointerMetrics;

/// Reads the current user settings. Values are queried at 96 DPI, which is
/// exactly one logical unit per pixel, so they are already in dp.
pub fn pointer_metrics() -> PointerMetrics {
    // SAFETY: plain read-only system queries without pointers or handles.
    let (millis, drag_x, drag_y, double_x) = unsafe {
        (
            GetDoubleClickTime(),
            GetSystemMetricsForDpi(SM_CXDRAG, 96),
            GetSystemMetricsForDpi(SM_CYDRAG, 96),
            GetSystemMetricsForDpi(SM_CXDOUBLECLK, 96),
        )
    };
    let positive = |value: i32, fallback: f32| {
        if value > 0 {
            value as f32
        } else {
            fallback
        }
    };
    PointerMetrics {
        double_click: Duration::from_millis(u64::from(if millis == 0 { 500 } else { millis })),
        drag_threshold_dp: positive(drag_x.max(drag_y), 4.0),
        double_click_slop_dp: positive(double_x, 4.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metrics_are_plausible() {
        let m = pointer_metrics();
        assert!((100..=5000).contains(&m.double_click.as_millis()));
        assert!(m.drag_threshold_dp >= 1.0 && m.drag_threshold_dp <= 64.0);
        assert!(m.double_click_slop_dp >= 1.0 && m.double_click_slop_dp <= 64.0);
    }
}
