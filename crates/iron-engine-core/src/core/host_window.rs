//! Window identity that does not depend on a windowing library.

/// Opaque id of a host window. The native host maps it to and from
/// `winit::window::WindowId` (which converts to and from `u64`); a web host can
/// use any stable number per canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HostWindowId(pub u64);

impl From<u64> for HostWindowId {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<HostWindowId> for u64 {
    fn from(value: HostWindowId) -> Self {
        value.0
    }
}

iron_thread_store::thread_store! {
    static NATIVE_WINDOWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the host of this thread opens secondary native windows (a desktop
/// window host). A widget that would hand content to a native window asks
/// first: with no such host (the web page, a phone, a headless test) nothing
/// would take the request, so it keeps the content on the main surface (K10).
pub fn native_windows_supported() -> bool {
    NATIVE_WINDOWS
        .try_with(std::cell::Cell::get)
        .unwrap_or(false)
}

/// Set by the host when it is created on this thread.
#[doc(hidden)]
pub fn set_native_windows_supported(on: bool) {
    let _ = NATIVE_WINDOWS.try_with(|c| c.set(on));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_windows_are_off_until_a_host_says_so() {
        assert!(!native_windows_supported());
        set_native_windows_supported(true);
        assert!(native_windows_supported());
        set_native_windows_supported(false);
    }

    #[test]
    fn round_trips_through_u64() {
        let id = HostWindowId::from(7);
        assert_eq!(u64::from(id), 7);
        assert_eq!(id, HostWindowId(7));
    }
}
