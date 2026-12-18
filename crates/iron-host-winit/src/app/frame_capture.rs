//! Capture of the presented frame through the GPU, for test drivers on
//! every platform (the web and Android have no window capture). The frame's
//! surface texture is copied to a buffer before it is presented and read back
//! when the GPU is done; nothing runs unless a capture was asked for.

use super::*;
use std::sync::{Arc, Mutex};

/// A frame being read back.
struct Readback {
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_row: u32,
    format: wgpu::TextureFormat,
    mapped: Arc<Mutex<Option<Result<(), wgpu::BufferAsyncError>>>>,
}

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
    /// The surface texture cannot be copied (no `COPY_SRC`, or not an 8-bit
    /// RGBA/BGRA format) and no [`PresentedFrameReader`] is set.
    NotCopyable {
        /// The surface format.
        format: wgpu::TextureFormat,
        /// The surface usages.
        usage: wgpu::TextureUsages,
    },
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
            Self::NotCopyable { format, usage } => {
                write!(f, "the frame cannot be copied ({format:?}, {usage:?})")
            }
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

/// Bytes per row of a copy: a multiple of 256.
fn padded_row(width: u32) -> u32 {
    (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
}

impl FrameCapture {
    /// Records the copy of `texture` into `encoder` when a capture waits.
    pub(super) fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
    ) {
        if !self.requested || self.readback.is_some() {
            return;
        }
        self.requested = false;
        let format = texture.format();
        let readable = matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::Rgba8UnormSrgb
                | wgpu::TextureFormat::Bgra8Unorm
                | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) || !readable {
            if self.reader.is_some() {
                self.read_after_present = true;
                return;
            }
            self.result = Some(Err(FrameCaptureError::NotCopyable {
                format,
                usage: texture.usage(),
            }));
            return;
        }
        let (width, height) = (texture.width(), texture.height());
        let padded_row = padded_row(width);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("iron frame capture"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.readback = Some(Readback {
            device: device.clone(),
            buffer,
            width,
            height,
            padded_row,
            format,
            mapped: Arc::default(),
        });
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
        let Some(readback) = &self.readback else {
            return;
        };
        let Ok(mapped) = readback.mapped.lock() else {
            return;
        };
        if mapped.is_some() {
            return;
        }
        drop(mapped);
        let slot = readback.mapped.clone();
        readback
            .buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(result);
                }
            });
    }

    /// Asks for a copy of the next presented frame. `false` when
    /// this surface cannot be copied.
    /// A capture was asked for and its frame is not recorded yet.
    pub(super) fn waiting(&self) -> bool {
        self.requested
    }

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
        let readback = self.readback.as_ref()?;
        // Native: let the device run the map callback. The web resolves it.
        let _ = readback.device.poll(wgpu::PollType::Poll);
        let state = readback.mapped.lock().ok()?.take()?;
        let readback = self.readback.take()?;
        if let Err(e) = state {
            return Some(Err(FrameCaptureError::Map(e)));
        }
        let bgra = matches!(
            readback.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let row = (readback.width * 4) as usize;
        let mut rgba = Vec::with_capacity(row * readback.height as usize);
        {
            let Ok(mapped) = readback.buffer.slice(..).get_mapped_range() else {
                return Some(Err(FrameCaptureError::NotReadable));
            };
            for line in mapped.chunks(readback.padded_row as usize) {
                let Some(line) = line.get(..row) else {
                    continue;
                };
                if bgra {
                    for [b, g, r, a] in line.as_chunks::<4>().0 {
                        rgba.extend_from_slice(&[*r, *g, *b, *a]);
                    }
                } else {
                    rgba.extend_from_slice(line);
                }
            }
        }
        readback.buffer.unmap();
        Some(Ok((readback.width, readback.height, rgba)))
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
            || sec.window.is_visible() == Some(false)
            || !sec.lifecycle.is_active();
        if sec.capture.waiting() && idle {
            if let (Some(device), Some(queue), Some(renderer), Some(text_renderer)) = (
                &self.device,
                &self.queue,
                &mut self.renderer,
                &mut self.text_renderer,
            ) {
                sec.render_offscreen(device, queue, renderer, text_renderer, &self.theme_manager);
            }
        }
        sec.capture.poll()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_capture_errors_keep_their_data_and_text() {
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
        let map = FrameCaptureError::Map(wgpu::BufferAsyncError);
        assert_eq!(
            map.to_string(),
            format!("frame capture: {}", wgpu::BufferAsyncError)
        );
        assert!(std::error::Error::source(&map).is_some());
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
