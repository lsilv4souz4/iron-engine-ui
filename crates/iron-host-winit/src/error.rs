//! Typed host errors.
//!
//! [`WinitApp::try_run`](crate::WinitApp::try_run) returns [`HostError`];
//! the older [`WinitApp::run`](crate::WinitApp::run) keeps its
//! `Box<dyn Error>` signature and delegates to it.

/// Why the native host could not start or keep running.
#[derive(Debug)]
#[non_exhaustive]
pub enum HostError {
    /// The winit event loop could not be created or failed while running.
    EventLoop(winit::error::EventLoopError),
    /// The GPU frame governor could not be set up.
    Gpu(iron_gpu_wgpu::GpuAdmissionError),
    /// Android: [`WinitApp::with_android_app`](crate::WinitApp) was not
    /// called before `run`.
    MissingAndroidApp,
    /// An app is already running in this process (a browser page runs
    /// one; its event loop cannot be created twice).
    AlreadyRunning,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EventLoop(e) => write!(f, "event loop error: {e}"),
            Self::Gpu(e) => write!(f, "GPU governor error: {e}"),
            Self::MissingAndroidApp => {
                f.write_str("Android: call WinitApp::with_android_app before run")
            }
            Self::AlreadyRunning => write!(
                f,
                "an app is already running here (one app per page; reload the page to start another)"
            ),
        }
    }
}

impl std::error::Error for HostError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::EventLoop(e) => Some(e),
            Self::Gpu(e) => Some(e),
            Self::MissingAndroidApp | Self::AlreadyRunning => None,
        }
    }
}

impl From<winit::error::EventLoopError> for HostError {
    fn from(e: winit::error::EventLoopError) -> Self {
        Self::EventLoop(e)
    }
}

#[cfg(test)]
mod tests {
    use super::HostError;

    #[test]
    fn gpu_error_displays_and_downcasts_from_box() {
        let e = HostError::Gpu(iron_gpu_wgpu::GpuAdmissionError::FramesInFlight {
            max_frames_in_flight: 0,
        });
        assert_eq!(
            e.to_string(),
            "GPU governor error: Expected 1..=64 frames and 0 < memory_low <= memory_high: max_frames_in_flight is 0"
        );
        assert!(std::error::Error::source(&e).is_some());
        let boxed: Box<dyn std::error::Error> = Box::new(e);
        assert!(boxed.downcast_ref::<HostError>().is_some());
        assert_eq!(
            HostError::MissingAndroidApp.to_string(),
            "Android: call WinitApp::with_android_app before run"
        );
    }
}
