//! The app renders on the UI's own GPU device and shows the result with
//! zero copies (`iron_gpu_wgpu::WgpuTextureExt::from_wgpu`).

use super::*;
#[cfg(feature = "wgpu")]
use iron_gpu_wgpu::GpuContext;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `wgpu::Instance`s this host created in the process.
static HOST_INSTANCES: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "wgpu")]
/// Counts one host-created `wgpu::Instance` (diagnostics).
pub(super) fn note_host_instance() {
    HOST_INSTANCES.fetch_add(1, Ordering::Relaxed);
}

impl WinitApp {
    #[cfg(feature = "wgpu")]
    /// The UI's device, queue and adapter, once the GPU is up (`None`
    /// before the first frame and while recovering from a GPU loss).
    /// Same wgpu version as the host (wgpu 30). Always `None` with
    /// [`GraphicsApi::Direct3d11`], which has no wgpu device to share: an app
    /// that needs it asks for [`GraphicsApi::Wgpu`] with
    /// [`with_graphics_api`](Self::with_graphics_api), and one that did not is
    /// warned in the log the first time.
    pub fn gpu_context(&self) -> Option<GpuContext> {
        let context = self.gpu.as_ref()?.context();
        if context.is_none() && !self.warned_no_wgpu.replace(true) {
            let message = "this content needs wgpu (3D, textures of the app's own GPU code), but \
                           the windows are drawn with Direct3D 11: add \
                           .with_graphics_api(GraphicsApi::Wgpu) to the WinitApp";
            log_warn!("[iron-engine-ui] {message}");
            self.telemetry_issue(
                iron_engine_core::core::telemetry::Severity::Warn,
                "wgpu_content_without_wgpu",
                message,
            );
        }
        context
    }

    #[cfg(feature = "wgpu")]
    /// Called once the GPU is ready, and again with a new context after the
    /// host recreated the device (GPU loss): create pipelines and textures
    /// here and register them with `TextureHandle::from_wgpu` (or
    /// `replace_wgpu` after a recovery). Makes the host open wgpu, unless the
    /// app fixed [`GraphicsApi::Direct3d11`], with which it is never called.
    /// To only know that the window draws, use
    /// [`with_on_renderer_ready`](Self::with_on_renderer_ready).
    pub fn with_on_gpu_ready(
        mut self,
        handler: impl FnMut(&mut WinitApp, &GpuContext) + 'static,
    ) -> Self {
        self.gpu_ready_handler = Some(Box::new(handler));
        self.graphics_needs.device_access = true;
        self
    }

    /// Called once the windows can draw, with the graphics API in use, and
    /// again after the host opened another device (GPU loss, or a resident app
    /// shown again). Runs before [`with_on_gpu_ready`](Self::with_on_gpu_ready).
    pub fn with_on_renderer_ready(
        mut self,
        handler: impl FnMut(&mut WinitApp, GraphicsApi) + 'static,
    ) -> Self {
        self.renderer_ready_handler = Some(Box::new(handler));
        self
    }

    #[cfg(feature = "wgpu")]
    /// Called on every frame the main window renders, right before the UI
    /// records its own commands: submit the app's render here (on the shared
    /// queue), so the UI frame samples finished content. Runs only when a
    /// frame renders; to get one, `touch` the texture handle. Makes the host
    /// open wgpu, as [`with_on_gpu_ready`](Self::with_on_gpu_ready) does.
    pub fn with_on_gpu_frame(mut self, handler: impl FnMut(&GpuContext) + 'static) -> Self {
        self.gpu_frame_handler = Some(Box::new(handler));
        self.graphics_needs.device_access = true;
        self
    }

    /// Diagnostics: GPU memory the UI owns (needs a tracker enabled with
    /// [`with_gpu_memory_tracker`](Self::with_gpu_memory_tracker)) and the
    /// number of `wgpu::Instance`s this host created.
    pub fn ui_gpu_memory(&self) -> iron_gpu_wgpu::UiGpuMemoryReport {
        let mut report = self.gpu_memory.ui_report();
        report.wgpu_instances = HOST_INSTANCES.load(Ordering::Relaxed);
        report
    }

    /// What the UI holds, by category (see [`UiMemoryReport`]).
    /// The per-kind GPU bytes need a tracker enabled with
    /// [`with_gpu_memory_tracker`](Self::with_gpu_memory_tracker); the rest
    /// is always filled. Opens an OS sample on each call: call it to measure,
    /// not every frame.
    pub fn memory_report(&self) -> UiMemoryReport {
        let snapshot = self.gpu_memory.snapshot();
        let by = |kind: iron_gpu_wgpu::GpuMemoryKind| {
            snapshot
                .live_bytes_by_kind
                .get(kind as usize)
                .copied()
                .unwrap_or_default()
        };
        use iron_gpu_wgpu::GpuMemoryKind as K;
        // Swapchain: the images in flight plus the one being drawn, at the
        // surface format's bytes per pixel (4, or 8 with EDR; an estimate:
        // the driver owns them).
        let images = u64::from(self.gpu_governor.policy().max_frames_in_flight.min(2)) + 1;
        let swapchain = if self.surface.is_open() {
            u64::from(self.width)
                * u64::from(self.height)
                * u64::from(self.surface.bytes_per_pixel())
                * images
        } else {
            0
        };
        let process_gpu = self.gpu_adapter.and_then(|adapter| {
            let monitor = crate::platform::shared()
                .memory
                .open_gpu_monitor(adapter)
                .ok()?;
            let sample = monitor.sample().ok()?;
            Some(sample.local_usage + sample.non_local_usage)
        });
        UiMemoryReport {
            tracking_enabled: snapshot.tracking_enabled,
            material_textures: by(K::MaterialTexture),
            glyph_atlas: by(K::GlyphAtlas),
            image_textures: by(K::ImageTexture),
            vertex_buffers: by(K::VertexBuffer),
            uniform_buffers: by(K::UniformBuffer),
            upload_buffers: by(K::UploadBuffer),
            profiling_buffers: by(K::ProfilingBuffer),
            effect_scratch: self.surface.effect_bytes(),
            flat_damage_frame: self.surface.kept_frame_bytes(),
            swapchain_estimate: swapchain,
            msaa_depth: 0,
            process_gpu,
        }
    }

    pub(super) fn notify_gpu_ready(&mut self) {
        if let (Some(api), Some(mut handler)) =
            (self.graphics_api(), self.renderer_ready_handler.take())
        {
            handler(self, api);
            self.renderer_ready_handler.get_or_insert(handler);
        }
        #[cfg(feature = "wgpu")]
        self.notify_gpu_context();
    }

    #[cfg(feature = "wgpu")]
    fn notify_gpu_context(&mut self) {
        let Some(mut handler) = self.gpu_ready_handler.take() else {
            return;
        };
        let Some(context) = self.gpu_context() else {
            self.gpu_ready_handler = Some(handler);
            return;
        };
        handler(self, &context);
        if self.gpu_ready_handler.is_none() {
            self.gpu_ready_handler = Some(handler);
        }
    }

    #[cfg(feature = "wgpu")]
    pub(super) fn run_gpu_frame_hook(&mut self) {
        if self.gpu_frame_handler.is_none() {
            return;
        }
        let Some(context) = self.gpu_context() else {
            return;
        };
        if let Some(handler) = &mut self.gpu_frame_handler {
            handler(&context);
        }
    }
}

/// Memory the UI holds, by category, in bytes
/// ([`WinitApp::memory_report`]). Compare two reports around a change to
/// see which part moved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UiMemoryReport {
    /// `false`: no tracker, the per-kind GPU bytes below are zero.
    pub tracking_enabled: bool,
    /// Textures of effects that sample the scene (glass, blur).
    pub material_textures: u64,
    /// Glyph atlas pages.
    pub glyph_atlas: u64,
    /// Images uploaded by the UI (textures).
    pub image_textures: u64,
    /// Instance and vertex buffers.
    pub vertex_buffers: u64,
    /// Uniform buffers.
    pub uniform_buffers: u64,
    /// Upload and other generic buffers.
    pub upload_buffers: u64,
    /// Timestamp query buffers (profiling only).
    pub profiling_buffers: u64,
    /// Scratch targets of the ordered executor's effects, released when idle.
    pub effect_scratch: u64,
    /// Persistent frame of partial repaint (`with_flat_damage`), released
    /// when idle.
    pub flat_damage_frame: u64,
    /// Swapchain images, estimated from the window size (driver-owned).
    pub swapchain_estimate: u64,
    /// MSAA and depth targets: always 0, the UI draws without them.
    pub msaa_depth: u64,
    /// GPU memory the OS charges to the whole process (local + shared),
    /// where the platform reports it (Windows). The device, its driver
    /// heaps and the compiled pipelines are this minus what is listed above
    /// and minus whatever the app allocated itself.
    pub process_gpu: Option<u64>,
}
