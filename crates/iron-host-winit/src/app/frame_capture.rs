//! Capture of the presented frame through the GPU, for test drivers on
//! every platform (the web and Android have no window capture). The frame's
//! surface texture is copied to a buffer before it is presented and read back
//! when the GPU is done; nothing runs unless a capture was asked for.

use super::*;

/// A captured frame: `(width, height, RGBA8)` in device pixels.
pub type FrameImage = (u32, u32, Vec<u8>);

/// Reads the frame just presented (`(width, height, RGBA8)`), for surfaces
/// that cannot be copied (WebGL): the web host reads its canvas.
pub type PresentedFrameReader = Box<dyn FnMut() -> Result<FrameImage, PresentedFrameReadError>>;

/// Why a [`PresentedFrameReader`] could not read the presented frame. The
/// messages come from the platform (on the web, the browser's exception).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PresentedFrameReadError {
    /// The surface the frame was presented to was not found (the engine
    /// canvas is missing, or is not a canvas).
    SurfaceMissing,
    /// The scratch surface the frame is copied into could not be made.
    Scratch(String),
    /// Copying the frame or reading its pixels failed.
    Read(String),
}

impl std::fmt::Display for PresentedFrameReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SurfaceMissing => f.write_str("frame read: the presented surface was not found"),
            Self::Scratch(message) => write!(f, "frame read: no scratch surface: {message}"),
            Self::Read(message) => write!(f, "frame read: {message}"),
        }
    }
}

impl std::error::Error for PresentedFrameReadError {}

/// Why a frame asked for by [`WinitApp::request_frame_capture`] or
/// [`WinitApp::request_secondary_capture`] could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameCaptureError {
    #[cfg(feature = "wgpu")]
    /// The surface texture cannot be copied (no `COPY_SRC`, or not an 8-bit
    /// RGBA/BGRA format) and no [`PresentedFrameReader`] is set.
    NotCopyable {
        /// The surface format.
        format: wgpu::TextureFormat,
        /// The surface usages.
        usage: wgpu::TextureUsages,
    },
    #[cfg(feature = "wgpu")]
    /// The GPU refused to map the copy.
    Map(wgpu::BufferAsyncError),
    /// The mapped copy could not be viewed.
    NotReadable,
    /// The secondary window closed before its frame arrived.
    WindowClosed {
        /// Id of the secondary window.
        window: u64,
    },
    /// The [`PresentedFrameReader`] failed.
    Reader(PresentedFrameReadError),
}

impl std::fmt::Display for FrameCaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            #[cfg(feature = "wgpu")]
            Self::NotCopyable { format, usage } => {
                write!(f, "the frame cannot be copied ({format:?}, {usage:?})")
            }
            #[cfg(feature = "wgpu")]
            Self::Map(error) => write!(f, "frame capture: {error}"),
            Self::NotReadable => f.write_str("frame capture: the copy is not readable"),
            Self::WindowClosed { window } => write!(f, "secondary window {window} closed"),
            Self::Reader(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for FrameCaptureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            #[cfg(feature = "wgpu")]
            Self::Map(error) => Some(error),
            Self::Reader(error) => Some(error),
            _ => None,
        }
    }
}

/// State of [`WinitApp::request_frame_capture`].
#[derive(Default)]
pub(super) struct FrameCapture {
    /// Reads the presented frame where the surface cannot be copied.
    reader: Option<PresentedFrameReader>,
    /// The reader runs right after this frame is presented.
    read_after_present: bool,
    /// The surface was configured so frames can be copied (`COPY_SRC`).
    pub(super) enabled: bool,
    /// The next presented frame is copied.
    requested: bool,
    readback: Option<Readback>,
    result: Option<Result<FrameImage, FrameCaptureError>>,
}

impl FrameCapture {
    /// Records the copy of `image` into `commands` when a capture waits.
    pub(super) fn encode(
        &mut self,
        gpu: &RenderDevice,
        commands: &mut renderer::FrameCommands,
        image: &renderer::FrameImage,
    ) {
        if !self.requested || self.readback.is_some() {
            return;
        }
        self.requested = false;
        match Readback::record(gpu, commands, image) {
            Ok(readback) => self.readback = Some(readback),
            Err(_) if self.reader.is_some() => self.read_after_present = true,
            Err(error) => self.result = Some(Err(error)),
        }
    }

    /// Right after the frame was presented: the reader takes it, when the
    /// surface could not be copied.
    pub(super) fn after_present(&mut self) {
        if !std::mem::take(&mut self.read_after_present) {
            return;
        }
        if let Some(reader) = &mut self.reader {
            self.result = Some(reader().map_err(FrameCaptureError::Reader));
        }
    }

    /// After the frame was submitted: asks the GPU to map the copy.
    pub(super) fn after_submit(&mut self) {
        if let Some(readback) = &self.readback {
            readback.map();
        }
    }

    /// The copy of a frame is on its way from the GPU.
    pub(super) fn copying(&self) -> bool {
        self.readback.is_some()
    }

    /// A capture was asked for and its frame is not recorded yet.
    pub(super) fn waiting(&self) -> bool {
        self.requested
    }

    /// Asks for a copy of the next presented frame. `false` when
    /// this surface cannot be copied.
    pub(super) fn request(&mut self) -> bool {
        if !self.enabled {
            return false;
        }
        self.requested = true;
        true
    }

    /// The capture once the GPU has it, as tightly packed RGBA8.
    pub(super) fn poll(&mut self) -> Option<Result<FrameImage, FrameCaptureError>> {
        if let Some(result) = self.result.take() {
            return Some(result);
        }
        let state = self.readback.as_ref()?.poll()?;
        let readback = self.readback.take()?;
        Some(state.and_then(|()| readback.into_pixels()))
    }
}

impl WinitApp {
    /// Lets the main window's frames be copied for
    /// [`request_frame_capture`](Self::request_frame_capture) (the surface
    /// gets `COPY_SRC` when the GPU offers it). Call before the window opens.
    pub fn with_frame_capture(mut self) -> Self {
        self.frame_capture.enabled = true;
        self
    }

    /// Reads the presented frame where the surface cannot be copied
    /// (WebGL): called right after the frame is presented, in the same task.
    pub fn set_presented_frame_reader(&mut self, reader: PresentedFrameReader) {
        self.frame_capture.reader = Some(reader);
    }

    /// The next presented frame of the main window is copied; read it
    /// with [`take_frame_capture`](Self::take_frame_capture) a few frames
    /// later. `false` when frame capture is off ([`with_frame_capture`](Self::with_frame_capture)).
    pub fn request_frame_capture(&mut self) -> bool {
        if !self.frame_capture.enabled {
            return false;
        }
        self.frame_capture.requested = true;
        self.redraw_invalidated = true;
        if let Some(win) = &self.window {
            request_redraw(win.as_ref(), &self.diagnostics);
        }
        true
    }

    /// The frame asked for by [`request_frame_capture`](Self::request_frame_capture),
    /// as `(width, height, RGBA8)` in device pixels, once the GPU has it.
    pub fn take_frame_capture(&mut self) -> Option<Result<FrameImage, FrameCaptureError>> {
        self.frame_capture.poll()
    }
}

impl WinitApp {
    /// The next frame of secondary window `window` is copied through
    /// the GPU, as [`request_frame_capture`](Self::request_frame_capture)
    /// does for the main window; read it with
    /// [`take_secondary_capture`](Self::take_secondary_capture). `false`
    /// when there is no such window or its frames cannot be copied (frame
    /// capture off, or a surface without `COPY_SRC`).
    pub fn request_secondary_capture(&mut self, window: u64) -> bool {
        let Some(sec) = self
            .secondary_windows
            .get_mut(&winit::window::WindowId::from(window))
        else {
            return false;
        };
        if !sec.capture.request() {
            return false;
        }
        request_redraw(&sec.window, &self.diagnostics);
        true
    }

    /// The frame asked for by
    /// [`request_secondary_capture`](Self::request_secondary_capture), once
    /// the GPU has it; an error when the window closed meanwhile.
    /// A window that draws no frame (minimized or hidden) has the
    /// frame drawn offscreen.
    pub fn take_secondary_capture(
        &mut self,
        window: u64,
    ) -> Option<Result<FrameImage, FrameCaptureError>> {
        let Some(sec) = self
            .secondary_windows
            .get_mut(&winit::window::WindowId::from(window))
        else {
            return Some(Err(FrameCaptureError::WindowClosed { window }));
        };
        let idle = sec.window.is_minimized() == Some(true)
            || super::headless::shown(&sec.window) == Some(false)
            || !sec.lifecycle.is_active();
        if sec.capture.waiting() && idle {
            if let Some(gpu) = &mut self.gpu {
                sec.render_offscreen(gpu, &self.theme_manager);
            }
        }
        sec.capture.poll()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(feature = "wgpu")]
    fn wgpu_capture_errors_keep_their_data_and_text() {
        let err = FrameCaptureError::NotCopyable {
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        };
        assert!(matches!(
            err,
            FrameCaptureError::NotCopyable {
                format: wgpu::TextureFormat::Rgba16Float,
                ..
            }
        ));
        assert_eq!(
            err.to_string(),
            "the frame cannot be copied (Rgba16Float, TextureUsages(RENDER_ATTACHMENT))"
        );
        let map = FrameCaptureError::Map(wgpu::BufferAsyncError);
        assert_eq!(
            map.to_string(),
            format!("frame capture: {}", wgpu::BufferAsyncError)
        );
        assert!(std::error::Error::source(&map).is_some());
    }

    #[test]
    fn frame_capture_errors_keep_their_data_and_text() {
        let mut app = WinitApp::new("capture", 64, 64);
        let closed = app.take_secondary_capture(42);
        assert!(matches!(
            closed,
            Some(Err(FrameCaptureError::WindowClosed { window: 42 }))
        ));
        assert_eq!(
            FrameCaptureError::WindowClosed { window: 42 }.to_string(),
            "secondary window 42 closed"
        );
        let reader =
            FrameCaptureError::Reader(PresentedFrameReadError::Scratch("no 2d context".into()));
        assert_eq!(
            reader.to_string(),
            "frame read: no scratch surface: no 2d context"
        );
        assert!(std::error::Error::source(&reader).is_some());
        assert_eq!(
            PresentedFrameReadError::SurfaceMissing.to_string(),
            "frame read: the presented surface was not found"
        );
        let read = PresentedFrameReadError::Read("tainted".into());
        assert!(matches!(read, PresentedFrameReadError::Read(_)));
        assert_eq!(read.to_string(), "frame read: tainted");
    }
}
