//! F7: app-owned GPU textures shown by the UI with zero copies.
//!
//! An app that renders with its own wgpu code on the **same device and
//! queue** the UI uses (the host hands them out, see `GpuContext`) registers
//! its `wgpu::TextureView` as a [`TextureHandle`] with
//! [`WgpuTextureExt::from_wgpu`]. `Md3Image`, pictures and
//! [`PaintCommand::ExternalTexture`](crate::PaintCommand::ExternalTexture)
//! then sample that view directly: no CPU readback, no upload, no copy.
//!
//! Each frame the app records and submits its render on the shared queue
//! **before** the UI submits its own frame (the host's per-frame hook runs
//! right before the UI encodes), then calls [`TextureHandle::touch`] when the
//! content changed: one repaint of the widgets showing it, nothing while it
//! rests. Queue submissions run in order, so the UI always samples finished
//! content.
//!
//! Contract:
//!
//! * wgpu version: the app must build against the **same wgpu major** as
//!   this crate (wgpu 30). A view from another wgpu version is another type
//!   and does not compile; a view from another device is a wgpu validation
//!   error.
//! * Contents are **premultiplied alpha**. With an `*Srgb` format the
//!   sampler decodes to linear light, as the UI expects; with a linear
//!   format (`Rgba16Float`, `Rgba8Unorm`) the values are taken as linear.
//! * The texture needs `TEXTURE_BINDING` usage and a filterable float
//!   format; the view must be 2D.
//! * Register and draw on the UI thread (the registry is per thread, which
//!   also keeps it valid on the web where wgpu types are not `Send`).
//! * The app owns the memory: it is not counted by the UI memory tracker.
//!   Releasing the handle drops the UI's reference to the view.

use crate::TextureHandle;
use iron_engine_core::scene::TextureError;
use std::cell::RefCell;
use std::collections::HashMap;

/// F7: the GPU the UI renders with, handed to the app so it can render on
/// the same device and queue (wgpu handles are reference counted: cloning is
/// cheap and keeps them alive). Valid until the host recreates the device
/// after a GPU loss; the host then hands out a new one.
#[derive(Debug, Clone)]
pub struct GpuContext {
    /// The UI's device.
    pub device: wgpu::Device,
    /// The UI's queue: submit app work here, before the UI frame.
    pub queue: wgpu::Queue,
    /// Adapter the device was created on.
    pub adapter_info: wgpu::AdapterInfo,
    /// Format of the window surface.
    pub surface_format: wgpu::TextureFormat,
}

#[derive(Debug, Clone)]
pub(crate) struct AppTexture {
    pub(crate) view: wgpu::TextureView,
    pub(crate) size: [u32; 2],
}

iron_thread_store::thread_store! {
    static APP_TEXTURES: RefCell<HashMap<TextureHandle, AppTexture>> =
        RefCell::new(HashMap::new());
}

/// The registered view of a GPU-backed handle, if any.
pub(crate) fn app_texture(handle: TextureHandle) -> Option<AppTexture> {
    APP_TEXTURES.with(|t| t.borrow().get(&handle).cloned())
}

/// Drops the views of released handles.
pub(crate) fn prune_app_textures() {
    APP_TEXTURES.with(|t| {
        let mut t = t.borrow_mut();
        if !t.is_empty() {
            t.retain(|handle, _| handle.is_live());
        }
    });
}

/// Number of app GPU textures registered on this thread.
pub fn app_texture_count() -> usize {
    APP_TEXTURES.with(|t| t.borrow().len())
}

fn check_format(format: wgpu::TextureFormat) -> Result<(), TextureError> {
    match format.sample_type(None, None) {
        Some(wgpu::TextureSampleType::Float { filterable: true }) => Ok(()),
        _ => Err(TextureError::UnsupportedFormat),
    }
}

/// F7: [`TextureHandle`] constructors over an app-owned wgpu texture.
pub trait WgpuTextureExt: Sized {
    /// Registers `view` (`size` in pixels, `format` of the texture) as a
    /// texture the UI draws without upload. See the [module docs](self).
    fn from_wgpu(
        view: wgpu::TextureView,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> Result<Self, TextureError>;
    /// Swaps the registered view (the app recreated its texture, for
    /// example at a new size) and repaints once.
    fn replace_wgpu(
        &self,
        view: wgpu::TextureView,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> Result<(), TextureError>;
}

impl WgpuTextureExt for TextureHandle {
    fn from_wgpu(
        view: wgpu::TextureView,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> Result<Self, TextureError> {
        check_format(format)?;
        let handle = TextureHandle::create_gpu_backed(size[0], size[1])?;
        APP_TEXTURES.with(|t| t.borrow_mut().insert(handle, AppTexture { view, size }));
        Ok(handle)
    }

    fn replace_wgpu(
        &self,
        view: wgpu::TextureView,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> Result<(), TextureError> {
        check_format(format)?;
        if !self.is_gpu_backed() {
            return Err(if self.is_live() {
                TextureError::NotGpuBacked
            } else {
                TextureError::Released
            });
        }
        APP_TEXTURES.with(|t| t.borrow_mut().insert(*self, AppTexture { view, size }));
        self.resize_gpu_backed(size[0], size[1])
    }
}
