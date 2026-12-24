//! The Direct3D 11 device: pipelines, textures, buffers and passes, with the
//! bytecode `examples/build_shaders.rs` makes from the WGSL of `iron-gpu-wgpu`.
//! `compose` decides what to draw.
#![allow(unsafe_code)]

use std::cell::{Cell, OnceCell};
use std::time::Duration;

use iron_engine_core::text::atlas::{GlyphAtlas, COLOR_PAGE_SIZE, DEFAULT_ATLAS_MAX_SIZE};
use iron_engine_core::text::quads::GlyphRuns;
use windows::core::{s, w, Interface, PCSTR};
use windows::Win32::Foundation::{
    CloseHandle, FARPROC, HANDLE, HMODULE, HWND, RECT, WAIT_OBJECT_0,
};
use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Threading::WaitForSingleObject;

use crate::compose::{Batches, Kept, Surfaces};
use crate::plan::VectorKind;
use crate::{Adapter, Error};

impl From<windows::core::Error> for Error {
    fn from(error: windows::core::Error) -> Self {
        Self::System(error.to_string())
    }
}

/// A swapchain says when it takes another frame; a resize repeats the flags.
const SWAPCHAIN_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// Room for the largest uniform block (a vector item, 2416 bytes).
const UNIFORM_BYTES: usize = 2560;

pub(crate) struct Pipeline {
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    /// `None` when the vertices come from their index alone.
    layout: Option<ID3D11InputLayout>,
}

/// One vertex input: format, buffer slot, byte offset.
type Input = (DXGI_FORMAT, u32, u32);

/// The shader pair `$name` with its inputs.
macro_rules! pipeline {
    ($device:expr, $name:literal, $class:expr, $inputs:expr) => {
        Pipeline::new(
            $device,
            include_bytes!(concat!("../shaders/", $name, ".vs.cso")),
            include_bytes!(concat!("../shaders/", $name, ".ps.cso")),
            $class,
            $inputs,
        )
    };
}

/// A vertex buffer rewritten every frame, grown by powers of two.
pub(crate) struct Instances {
    buffer: Option<ID3D11Buffer>,
    capacity: usize,
}

/// A texture the shaders sample.
pub(crate) struct Page {
    pub view: ID3D11ShaderResourceView,
    texture: ID3D11Texture2D,
    pub width: u32,
    pub height: u32,
}

/// A texture that is drawn to, copied and sampled (scene, layers, blur). Only
/// [`Gpu::draw_reading`] samples it, which notes that it is an input.
pub(crate) struct Surface {
    page: Page,
    target: ID3D11RenderTargetView,
}

/// Where a pass draws.
#[derive(Clone, Copy)]
pub(crate) struct Output<'a> {
    pub view: &'a ID3D11RenderTargetView,
    pub size: [u32; 2],
    /// Pixels it may write: x, y, width, height.
    pub scissor: [u32; 4],
}

pub(crate) struct Pipelines {
    pub primitive: Pipeline,
    pub text: Pipeline,
    /// The others, each made when the first frame needs it.
    rare: [OnceCell<Pipeline>; Rare::COUNT],
}

/// What not every app draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rare {
    Texture,
    VectorFill,
    VectorStroke,
    VectorPoints,
    VectorRects,
    VectorSegments,
    VectorMesh,
    Material,
    MaterialBlur,
    Present,
    Group,
}

impl Rare {
    const COUNT: usize = 11;
}

/// The device, its pipelines and what every window shares.
pub struct Gpu {
    pub(crate) device: ID3D11Device,
    context: ID3D11DeviceContext1,
    factory: IDXGIFactory2,
    pub(crate) pipelines: Pipelines,
    blend: ID3D11BlendState,
    /// Replaces, multiplied by a factor: the last pass of an extended range.
    scaled: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    linear: ID3D11SamplerState,
    nearest: ID3D11SamplerState,
    uniforms: ID3D11Buffer,
    /// What `uniforms` holds, to skip equal writes.
    written: Vec<f32>,
    instances: Instances,
    /// The surfaces bound as inputs (t0 and t1), by the address of their
    /// target view; zero for none.
    reading: Cell<[usize; 2]>,
    pub(crate) mask: Option<Page>,
    pub(crate) color: Option<Page>,
    /// Geometry and app textures kept between frames.
    pub(crate) kept: Kept,
    pub(crate) batches: Batches,
    pub(crate) atlas: GlyphAtlas,
    pub(crate) runs: GlyphRuns,
    adapter: Adapter,
    driver: String,
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gpu")
            .field("adapter", &self.adapter)
            .finish_non_exhaustive()
    }
}

/// The swapchain of one window, or a texture with no window.
pub struct Target {
    swapchain: Option<IDXGISwapChain2>,
    _composition: Option<Composition>,
    /// Signaled when the swapchain takes another frame.
    ready: Option<HANDLE>,
    texture: Option<ID3D11Texture2D>,
    pub(crate) view: Option<ID3D11RenderTargetView>,
    pub(crate) surfaces: Surfaces,
    /// What white is multiplied by, in extended range.
    white: Option<f32>,
    width: u32,
    height: u32,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("size", &self.size())
            .field("window", &self.swapchain.is_some())
            .finish_non_exhaustive()
    }
}

/// What shows a see-through swapchain in its window, for as long as it lives.
struct Composition {
    _device: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

impl Composition {
    /// Shows `swapchain` over the whole of `window`, under its child windows.
    fn new(
        device: &ID3D11Device,
        window: HWND,
        swapchain: &IDXGISwapChain1,
    ) -> Result<Self, Error> {
        type CreateDevice = unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *const windows::core::GUID,
            *mut *mut std::ffi::c_void,
        ) -> windows::core::HRESULT;
        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: the library is the system's and is never unloaded, the
        // exported function has the signature of the type, and the interface
        // it returns is the one asked for. Looked up instead of linked, as
        // `D3D11CreateDevice` is.
        unsafe {
            let library = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
            let create = std::mem::transmute::<FARPROC, Option<CreateDevice>>(GetProcAddress(
                library,
                s!("DCompositionCreateDevice"),
            ))
            .ok_or("no DirectComposition")?;
            let mut made = std::ptr::null_mut();
            create(dxgi.as_raw(), &IDCompositionDevice::IID, &mut made).ok()?;
            if made.is_null() {
                return Err("no composition device".into());
            }
            let composer = IDCompositionDevice::from_raw(made);
            let target = composer.CreateTargetForHwnd(window, false)?;
            let visual = composer.CreateVisual()?;
            visual.SetContent(swapchain)?;
            target.SetRoot(&visual)?;
            composer.Commit()?;
            Ok(Self {
                _device: composer,
                _target: target,
                _visual: visual,
            })
        }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        if let Some(ready) = self.ready.take() {
            // SAFETY: the handle came from this swapchain and is closed once.
            let _ = unsafe { CloseHandle(ready) };
        }
    }
}

/// `D3D11CreateDevice`, from the system's copy of the library. Looked up
/// instead of linked: a linked library is loaded by every program that only
/// contains this renderer.
pub(crate) fn create_device_function() -> Result<PFN_D3D11_CREATE_DEVICE, Error> {
    // SAFETY: the library is the system's and is never unloaded, and the
    // exported function has the signature of the type.
    unsafe {
        let library = LoadLibraryExW(w!("d3d11.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let function = GetProcAddress(library, s!("D3D11CreateDevice"));
        Ok(std::mem::transmute::<FARPROC, PFN_D3D11_CREATE_DEVICE>(
            function,
        ))
    }
}

fn describe(adapter: &IDXGIAdapter) -> Adapter {
    // SAFETY: a COM call on a live adapter.
    let Ok(desc) = (unsafe { adapter.GetDesc() }) else {
        return Adapter::default();
    };
    let name = desc.Description.split(|c| *c == 0).next().unwrap_or(&[]);
    Adapter {
        name: String::from_utf16_lossy(name),
        vendor: desc.VendorId,
        device: desc.DeviceId,
        // An integrated card reports at most a token amount of its own memory.
        discrete: desc.DedicatedVideoMemory >= 1 << 30,
        // The software renderer of Windows.
        software: (desc.VendorId, desc.DeviceId) == (0x1414, 0x8c),
    }
}

/// The version of the card's driver, as Windows shows it (`32.0.15.6094`);
/// empty when the system does not say.
fn driver_version(adapter: &IDXGIAdapter) -> String {
    // SAFETY: a COM call on a live adapter; the identifier outlives it.
    unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
        .map(version_text)
        .unwrap_or_default()
}

/// The four 16-bit numbers of a driver version, highest first.
fn version_text(version: i64) -> String {
    let part = |shift: u32| (version >> shift) & 0xffff;
    format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0))
}

/// A device, its context and its card.
pub(crate) type Opened = (ID3D11Device, ID3D11DeviceContext1, IDXGIAdapter);

/// The default card, with the threads that suit it.
pub(crate) fn open_card(more: D3D11_CREATE_DEVICE_FLAG) -> Result<Opened, Error> {
    // The driver keeps to the thread that draws: its own threads cost more
    // than they save in an interface (3.5 MB and a quarter of the CPU
    // time of a two-window app).
    let alone = D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
    let opened = open_device(more | alone)?;
    if describe(&opened.2).software {
        // Windows' own renderer draws with those threads.
        return open_device(more);
    }
    Ok(opened)
}

/// The default card, used by one thread at a time.
fn open_device(more: D3D11_CREATE_DEVICE_FLAG) -> Result<Opened, Error> {
    let create = create_device_function()?.ok_or("no D3D11CreateDevice")?;
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | more;
    let levels = [D3D_FEATURE_LEVEL_11_0];
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    // SAFETY: the signature is the documented one; every pointer passed
    // outlives the call.
    unsafe {
        create(
            windows::core::Ref::default(),
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            flags.0,
            levels.as_ptr(),
            levels.len() as u32,
            D3D11_SDK_VERSION,
            (&mut device).into(),
            std::ptr::null_mut(),
            (&mut context).into(),
        )
        .ok()?;
    }
    let device = device.ok_or("no device")?;
    // Direct3D 11.1 (Windows 8): clears a rectangle of a target.
    let context = context.ok_or("no context")?.cast()?;
    // SAFETY: COM calls on live interfaces.
    let adapter = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()? };
    Ok((device, context, adapter))
}

pub(crate) fn bytes_of<T: Copy>(values: &[T]) -> &[u8] {
    // SAFETY: callers pass `f32` and `repr(C)` structs of `f32` only.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

impl Gpu {
    /// Opens the default card and makes every pipeline. Loads `d3d11.dll`.
    /// May run on another thread than the one that draws later.
    pub fn new() -> Result<Self, Error> {
        Self::on(open_card(D3D11_CREATE_DEVICE_FLAG::default())?)
    }

    /// Makes what every window shares on an open device.
    pub(crate) fn on((device, context, adapter): Opened) -> Result<Self, Error> {
        // SAFETY: a COM call on a live adapter.
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };
        let driver = driver_version(&adapter);
        let adapter = describe(&adapter);
        let pipelines = Pipelines::new(&device)?;

        // Premultiplied alpha, as both wgpu pipelines blend.
        let mut blend_desc = D3D11_BLEND_DESC::default();
        if let Some(target) = blend_desc.RenderTarget.first_mut() {
            *target = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
        }
        let (mut blend, mut scaled) = (None, None);
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe { device.CreateBlendState(&blend_desc, Some(&mut blend))? };
        if let Some(target) = blend_desc.RenderTarget.first_mut() {
            target.SrcBlend = D3D11_BLEND_BLEND_FACTOR;
            target.DestBlend = D3D11_BLEND_ZERO;
            target.DestBlendAlpha = D3D11_BLEND_ZERO;
        }
        // SAFETY: as above.
        unsafe { device.CreateBlendState(&blend_desc, Some(&mut scaled))? };
        let raster_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ScissorEnable: true.into(),
            ..Default::default()
        };
        let mut raster = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe { device.CreateRasterizerState(&raster_desc, Some(&mut raster))? };
        let sampler = |filter| -> Result<ID3D11SamplerState, Error> {
            let desc = D3D11_SAMPLER_DESC {
                Filter: filter,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            // SAFETY: COM calls on live interfaces; every descriptor, slice and out
            // pointer passed outlives the call.
            unsafe { device.CreateSamplerState(&desc, Some(&mut sampler))? };
            Ok(sampler.ok_or("no sampler")?)
        };
        let linear = sampler(D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT)?;
        let nearest = sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?;
        let uniform_desc = D3D11_BUFFER_DESC {
            ByteWidth: UNIFORM_BYTES as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let mut uniforms = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe { device.CreateBuffer(&uniform_desc, None, Some(&mut uniforms))? };

        let mut atlas = GlyphAtlas::new(1024);
        atlas.set_max_size(DEFAULT_ATLAS_MAX_SIZE);
        Ok(Self {
            device,
            context,
            factory,
            pipelines,
            blend: blend.ok_or("no blend state")?,
            scaled: scaled.ok_or("no blend state")?,
            raster: raster.ok_or("no rasterizer state")?,
            linear,
            nearest,
            uniforms: uniforms.ok_or("no uniform buffer")?,
            written: Vec::new(),
            instances: Instances::new(),
            reading: Cell::default(),
            mask: None,
            color: None,
            kept: Kept::default(),
            batches: Batches::default(),
            atlas,
            runs: GlyphRuns::new(),
            adapter,
            driver,
        })
    }

    /// The card in use.
    pub fn adapter(&self) -> &Adapter {
        &self.adapter
    }

    /// The version of the card's driver, such as `32.0.15.6094`; empty when
    /// the system does not say.
    pub fn driver_version(&self) -> &str {
        &self.driver
    }

    /// A flip-model swapchain on `window` (an `HWND`), drawn as sRGB, with at
    /// most `latency` frames waiting for the display. A window has one at a
    /// time.
    pub fn target(
        &self,
        window: isize,
        [width, height]: [u32; 2],
        latency: u32,
    ) -> Result<Target, Error> {
        self.open_target(window, [width, height], latency, false, None)
    }

    /// Like [`target`](Self::target), but the alpha of the frame lets what is
    /// behind the window through: the system's window material, or the
    /// desktop. The color is premultiplied. It goes
    /// through DirectComposition, the only way Windows takes that alpha.
    pub fn see_through_target(
        &self,
        window: isize,
        size: [u32; 2],
        latency: u32,
    ) -> Result<Target, Error> {
        self.open_target(window, size, latency, true, None)
    }

    /// Like [`target`](Self::target), in half float and linear light, where
    /// what is brighter than white shows brighter. `white` is the level
    /// [`extended_white`](crate::extended_white) gives for the display, which
    /// keeps the interface as bright as the other apps; `see_through` is as in
    /// [`see_through_target`](Self::see_through_target).
    pub fn extended_target(
        &self,
        window: isize,
        size: [u32; 2],
        latency: u32,
        see_through: bool,
        white: f32,
    ) -> Result<Target, Error> {
        self.open_target(window, size, latency, see_through, Some(white))
    }

    fn open_target(
        &self,
        window: isize,
        [width, height]: [u32; 2],
        latency: u32,
        see_through: bool,
        white: Option<f32>,
    ) -> Result<Target, Error> {
        // The one the window had before may still wait to be destroyed.
        self.collect_freed();
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width.max(1),
            Height: height.max(1),
            // Windows reads half float as linear sRGB without an upper limit.
            Format: match white {
                Some(_) => DXGI_FORMAT_R16G16B16A16_FLOAT,
                None => DXGI_FORMAT_B8G8R8A8_UNORM,
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: if see_through {
                DXGI_ALPHA_MODE_PREMULTIPLIED
            } else {
                DXGI_ALPHA_MODE_IGNORE
            },
            Flags: SWAPCHAIN_FLAGS.0 as u32,
            ..Default::default()
        };
        let window = HWND(window as *mut _);
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        let (swapchain, ready, shown_by) = unsafe {
            let (swapchain, shown_by) = if see_through {
                let swapchain =
                    self.factory
                        .CreateSwapChainForComposition(&self.device, &desc, None)?;
                let shown_by = Composition::new(&self.device, window, &swapchain)?;
                (swapchain, Some(shown_by))
            } else {
                let swapchain =
                    self.factory
                        .CreateSwapChainForHwnd(&self.device, window, &desc, None, None)?;
                // The host decides what Alt+Enter does.
                self.factory
                    .MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER)?;
                (swapchain, None)
            };
            let swapchain: IDXGISwapChain2 = swapchain.cast()?;
            swapchain.SetMaximumFrameLatency(latency.max(1))?;
            let ready = swapchain.GetFrameLatencyWaitableObject();
            (swapchain, ready, shown_by)
        };
        let mut target = Target {
            swapchain: Some(swapchain),
            _composition: shown_by,
            ready: (!ready.is_invalid()).then_some(ready),
            texture: None,
            view: None,
            surfaces: Surfaces::default(),
            white,
            width: desc.Width,
            height: desc.Height,
        };
        self.bind_view(&mut target)?;
        Ok(target)
    }

    /// A target with no window.
    pub fn offscreen(&self, size: [u32; 2]) -> Result<Target, Error> {
        self.open_offscreen(size, None)
    }

    fn open_offscreen(&self, size: [u32; 2], white: Option<f32>) -> Result<Target, Error> {
        let size = size.map(|v| v.max(1));
        let surface = Surface::new(&self.device, size, view_format(white))?;
        Ok(Target {
            swapchain: None,
            _composition: None,
            ready: None,
            texture: Some(surface.page.texture),
            view: Some(surface.target),
            surfaces: Surfaces::default(),
            white,
            width: size[0],
            height: size[1],
        })
    }

    fn bind_view(&self, target: &mut Target) -> Result<(), Error> {
        let buffer = target.buffer()?;
        let desc = D3D11_RENDER_TARGET_VIEW_DESC {
            Format: view_format(target.white),
            ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let mut view = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.device
                .CreateRenderTargetView(&buffer, Some(&desc), Some(&mut view))?;
        }
        target.view = view;
        Ok(())
    }

    /// Fits the swapchain to its window.
    pub fn resize(&self, target: &mut Target, size: [u32; 2]) -> Result<(), Error> {
        let [width, height] = size.map(|v| v.max(1));
        if (target.width, target.height) == (width, height) {
            return Ok(());
        }
        let Some(swapchain) = &target.swapchain else {
            return Err("an offscreen target has a fixed size".into());
        };
        target.view = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.context.OMSetRenderTargets(None, None);
            swapchain.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, SWAPCHAIN_FLAGS)?;
        }
        target.width = width;
        target.height = height;
        self.bind_view(target)
    }

    /// State that no pass changes; called once a frame.
    pub(crate) fn begin(&self) {
        let uniforms = [Some(self.uniforms.clone())];
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            let context = &self.context;
            context.RSSetState(&self.raster);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetConstantBuffers(0, Some(&uniforms));
            context.PSSetConstantBuffers(0, Some(&uniforms));
        }
    }

    /// Draws go to `output` from here on, blended or replacing.
    pub(crate) fn bind(&self, output: Output<'_>, blended: bool) {
        self.stop_reading(output.view);
        let viewport = D3D11_VIEWPORT {
            Width: output.size[0] as f32,
            Height: output.size[1] as f32,
            MaxDepth: 1.0,
            ..Default::default()
        };
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            let context = &self.context;
            context.OMSetRenderTargets(Some(&[Some(output.view.clone())]), None);
            context.RSSetViewports(Some(&[viewport]));
            context.RSSetScissorRects(Some(&[rect(output.scissor)]));
            context.OMSetBlendState(blended.then_some(&self.blend), None, u32::MAX);
        }
    }

    /// The whole of `output` is replaced from here on, its color multiplied
    /// by `white`.
    pub(crate) fn bind_scaled(&self, output: Output<'_>, white: f32) {
        self.bind(output, false);
        let factor = [white, white, white, 1.0];
        // SAFETY: a COM call on live interfaces; the factor outlives it.
        unsafe {
            self.context
                .OMSetBlendState(&self.scaled, Some(&factor), u32::MAX)
        };
    }

    pub(crate) fn clear(&self, output: Output<'_>, color: [f32; 4]) {
        let area = [rect(output.scissor)];
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe { self.context.ClearView(output.view, &color, Some(&area)) };
    }

    pub(crate) fn set_uniforms(&mut self, values: Vec<f32>) -> Result<(), Error> {
        if values != self.written {
            write_buffer(&self.context, &self.uniforms, &[bytes_of(&values)])?;
            self.written = values;
        }
        Ok(())
    }

    /// `views` in the texture registers from `first`, with one sampler.
    pub(crate) fn set_textures(
        &self,
        first: u32,
        views: &[Option<ID3D11ShaderResourceView>],
        nearest: bool,
    ) {
        let sampler = if nearest { &self.nearest } else { &self.linear };
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.context.PSSetShaderResources(first, Some(views));
            self.context
                .PSSetSamplers(0, Some(&[Some(sampler.clone())]));
        }
    }

    /// Copies `area` of `source` to the top left corner of `to`.
    pub(crate) fn copy(&self, source: &Surface, area: [u32; 4], to: &Surface) {
        let [x, y, width, height] = area;
        let area = D3D11_BOX {
            left: x,
            top: y,
            front: 0,
            right: x + width,
            bottom: y + height,
            back: 1,
        };
        let (source, to) = (&source.page.texture, &to.page.texture);
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.context
                .CopySubresourceRegion(to, 0, 0, 0, 0, source, 0, Some(&area));
        }
    }

    /// Draws `vertices` made by the vertex shader alone.
    pub(crate) fn draw_generated(&self, pipeline: Rare, vertices: u32) -> Result<(), Error> {
        self.use_pipeline(self.pipelines.rare(&self.device, pipeline)?);
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe { self.context.Draw(vertices, 0) };
        Ok(())
    }

    /// Draws a triangle that covers the output and reads `sources` (t0 and t1).
    /// They stay bound until [`bind`](Self::bind) draws to one of them.
    pub(crate) fn draw_reading(
        &self,
        pipeline: Rare,
        sources: [Option<&Surface>; 2],
    ) -> Result<(), Error> {
        let views = sources.map(|s| Some(s?.page.view.clone()));
        self.set_textures(0, &views, false);
        self.reading
            .set(sources.map(|s| s.map_or(0, |s| s.target.as_raw() as usize)));
        self.draw_generated(pipeline, 3)
    }

    /// Lets go of the inputs when `output` is one of them: a texture is not
    /// read and drawn to at once. Every draw sets the inputs it needs.
    fn stop_reading(&self, output: &ID3D11RenderTargetView) {
        if self.reading.get().contains(&(output.as_raw() as usize)) {
            // SAFETY: a COM call on live interfaces; the slice outlives it.
            unsafe { self.context.PSSetShaderResources(0, Some(&[None, None])) };
            self.reading.set([0; 2]);
        }
    }

    /// Draws `count` quads whose instances start at byte `offset`.
    pub(crate) fn draw_instances(&self, pipeline: &Pipeline, stride: u32, offset: u32, count: u32) {
        if count == 0 {
            return;
        }
        self.use_pipeline(pipeline);
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.context.IASetVertexBuffers(
                0,
                1,
                Some(&self.instances.buffer),
                Some(&stride),
                Some(&offset),
            );
            self.context.DrawInstanced(6, count, 0, 0);
        }
    }

    /// Draws one range of a vector scene's buffer.
    pub(crate) fn draw_vector(
        &self,
        kind: VectorKind,
        buffer: &ID3D11Buffer,
        (offset, count): (u32, u32),
    ) -> Result<(), Error> {
        let (pipeline, slots, stride) = match kind {
            VectorKind::Fill => (Rare::VectorFill, 1, 44),
            VectorKind::Stroke => (Rare::VectorStroke, 4, 12),
            VectorKind::Points => (Rare::VectorPoints, 1, 16),
            VectorKind::Rects => (Rare::VectorRects, 1, 24),
            VectorKind::Segments => (Rare::VectorSegments, 1, 20),
            VectorKind::Mesh => (Rare::VectorMesh, 1, 12),
        };
        self.use_pipeline(self.pipelines.rare(&self.device, pipeline)?);
        let buffers = [0; 4].map(|_| Some(buffer.clone()));
        let strides = [stride; 4];
        let offsets = [0, 1, 2, 3].map(|slot| offset + slot * stride);
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.context.IASetVertexBuffers(
                0,
                slots,
                Some(buffers.as_ptr()),
                Some(strides.as_ptr()),
                Some(offsets.as_ptr()),
            );
            if matches!(kind, VectorKind::Fill | VectorKind::Mesh) {
                self.context.Draw(count, 0);
            } else {
                self.context.DrawInstanced(6, count, 0, 0);
            }
        }
        Ok(())
    }

    fn use_pipeline(&self, pipeline: &Pipeline) {
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.context.IASetInputLayout(pipeline.layout.as_ref());
            self.context.VSSetShader(&pipeline.vertex, None);
            self.context.PSSetShader(&pipeline.pixel, None);
        }
    }

    /// A buffer written once, for the geometry of a vector scene.
    pub(crate) fn geometry(&self, data: &[u32]) -> Result<ID3D11Buffer, Error> {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of_val(data) as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            ..Default::default()
        };
        let contents = D3D11_SUBRESOURCE_DATA {
            pSysMem: data.as_ptr().cast(),
            ..Default::default()
        };
        let mut buffer = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.device
                .CreateBuffer(&desc, Some(&contents), Some(&mut buffer))?;
        }
        Ok(buffer.ok_or("no geometry buffer")?)
    }

    /// Sends the frame's instances: the shapes and, after them, the glyphs.
    pub(crate) fn upload_instances(&mut self) -> Result<(), Error> {
        let parts = [
            bytes_of(&self.batches.primitives),
            bytes_of(&self.batches.glyphs),
        ];
        self.instances.write(&self.device, &self.context, parts)
    }

    /// Replaces the pixels of `page` (RGBA, 8 bits).
    pub(crate) fn write_page(&self, page: &Page, pixels: &[u8]) {
        page.write_rows(&self.context, pixels, 4, 0, page.height);
    }

    /// Every glyph of the last frame fit the atlas.
    pub fn drew_all_text(&self) -> bool {
        !self.atlas.overflowed()
    }

    /// Sends the atlas rows rasterized since the last call.
    pub(crate) fn upload_atlas(&mut self) -> Result<(), Error> {
        let atlas = &mut self.atlas;
        let fresh = self
            .mask
            .as_ref()
            .is_none_or(|p| (p.width, p.height) != (atlas.width, atlas.height));
        if fresh {
            self.mask = Some(Page::new(
                &self.device,
                atlas.width,
                atlas.height,
                DXGI_FORMAT_R8_UNORM,
            )?);
        }
        // A new texture only needs the rows in use: nothing samples the rest.
        // Sending them would read pages of the atlas never written.
        let rows = if fresh {
            Some((0, atlas.used_end()))
        } else {
            atlas.pending_upload_rows()
        };
        if let (Some(page), Some((start, end))) = (&self.mask, rows) {
            page.write_rows(&self.context, &atlas.pixels, 1, start, end);
            atlas.uploaded();
        }
        if atlas.color_pixels().is_some() {
            let fresh = self.color.is_none();
            if fresh {
                self.color = Some(Page::new(
                    &self.device,
                    COLOR_PAGE_SIZE,
                    COLOR_PAGE_SIZE,
                    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                )?);
            }
            let rows = if fresh {
                Some((0, COLOR_PAGE_SIZE))
            } else {
                atlas.pending_color_rows()
            };
            if let (Some(page), Some((start, end)), Some(pixels)) =
                (&self.color, rows, atlas.color_pixels())
            {
                page.write_rows(&self.context, pixels, 4, start, end);
                atlas.color_uploaded();
            }
        }
        Ok(())
    }

    /// Direct3D 11 keeps what was dropped until the context lets go of it: a
    /// closed window's swapchain, the textures of a hidden one.
    pub fn collect_freed(&self) {
        // SAFETY: COM calls on a live context.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }

    /// Gives back the instance buffer a past peak left oversized; the next
    /// frame makes one of its size.
    pub fn release_idle_capacity(&mut self) {
        self.instances = Instances::new();
        self.batches = Batches::default();
    }

    /// Shows what was drawn.
    pub fn present(&self, target: &Target) -> Result<(), Error> {
        if let Some(swapchain) = &target.swapchain {
            // SAFETY: COM calls on live interfaces; every descriptor, slice and out
            // pointer passed outlives the call.
            unsafe { swapchain.Present(1, DXGI_PRESENT(0)).ok()? };
        }
        Ok(())
    }

    /// What was drawn, as BGRA rows; an extended range ends at white. Call it
    /// before `present`; it waits for the card.
    pub fn read_pixels(&self, target: &Target) -> Result<Vec<u8>, Error> {
        let rows = self.read_rows(target)?;
        let Some(white) = target.white else {
            return Ok(rows);
        };
        let pixels = rows.as_chunks::<8>().0.iter().flat_map(|&pixel| {
            let [r, g, b, a] = half_pixel(pixel);
            let shown = |v: f32| (linear_to_srgb(v / white) * 255.0).round() as u8;
            [
                shown(b),
                shown(g),
                shown(r),
                (a.clamp(0.0, 1.0) * 255.0).round() as u8,
            ]
        });
        Ok(pixels.collect())
    }

    /// The bytes of the target, row by row.
    fn read_rows(&self, target: &Target) -> Result<Vec<u8>, Error> {
        let buffer = target.buffer()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe { buffer.GetDesc(&mut desc) };
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        let mut staging = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            self.device
                .CreateTexture2D(&desc, None, Some(&mut staging))?
        };
        let staging = staging.ok_or("no staging texture")?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let row = desc.Width as usize * if target.white.is_some() { 8 } else { 4 };
        let mut pixels = Vec::with_capacity(row * desc.Height as usize);
        // SAFETY: the staging texture is mapped for reading: each of its
        // `Height` rows holds at least `row` bytes at `RowPitch` steps.
        unsafe {
            self.context.CopyResource(&staging, &buffer);
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for y in 0..desc.Height as usize {
                let start = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(start, row));
            }
            self.context.Unmap(&staging, 0);
        }
        Ok(pixels)
    }
}

/// How a target is drawn to: sRGB, or half float in extended range.
fn view_format(white: Option<f32>) -> DXGI_FORMAT {
    match white {
        Some(_) => DXGI_FORMAT_R16G16B16A16_FLOAT,
        None => DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    }
}

/// The four half floats of a pixel.
fn half_pixel(pixel: [u8; 8]) -> [f32; 4] {
    let [r0, r1, g0, g1, b0, b1, a0, a1] = pixel;
    [[r0, r1], [g0, g1], [b0, b1], [a0, a1]].map(|bytes| {
        let half = u16::from_le_bytes(bytes);
        let sign = if half >> 15 == 0 { 1.0 } else { -1.0 };
        let (exponent, fraction) = (i32::from(half >> 10 & 31), f32::from(half & 1023));
        sign * match exponent {
            0 => fraction * 2.0f32.powi(-24),
            _ => (1024.0 + fraction) * 2.0f32.powi(exponent - 25),
        }
    })
}

fn linear_to_srgb(v: f32) -> f32 {
    match v.clamp(0.0, 1.0) {
        v if v <= 0.003_130_8 => v * 12.92,
        v => 1.055 * v.powf(1.0 / 2.4) - 0.055,
    }
}

/// Waits for `signal`, a handle of [`Target::frame_signal`], and takes it;
/// `false` when it did not come in `limit`.
pub fn wait_signal(signal: isize, limit: Duration) -> bool {
    let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: no memory is passed; a handle that is not valid is an error.
    unsafe { WaitForSingleObject(HANDLE(signal as *mut _), limit) == WAIT_OBJECT_0 }
}

impl Target {
    /// Width and height in pixels.
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// The handle signaled when the window takes another frame, for
    /// [`wait_signal`] or the app's event loop. Each signal is for one frame:
    /// wait for it once before each one presented. It is valid as long as the
    /// target.
    pub fn frame_signal(&self) -> Option<isize> {
        self.ready.map(|handle| handle.0 as isize)
    }

    /// What the white of the interface is multiplied by, in extended range
    /// (see [`Gpu::extended_target`]).
    pub fn white(&self) -> Option<f32> {
        self.white
    }

    /// Follows the display's brightness; only in extended range.
    pub fn set_white(&mut self, white: f32) {
        if let Some(level) = &mut self.white {
            *level = white;
        }
    }

    /// Gives back the textures effects were composed in: all of them, or
    /// those the last frame did not use.
    pub fn release_surfaces(&mut self, all: bool) {
        if all {
            self.surfaces = Surfaces::default();
        } else {
            self.surfaces.trim();
        }
    }

    /// Bytes of those textures.
    pub fn surface_bytes(&self) -> u64 {
        self.surfaces.bytes()
    }

    fn buffer(&self) -> Result<ID3D11Texture2D, Error> {
        match (&self.swapchain, &self.texture) {
            // SAFETY: a COM call on a live swapchain.
            (Some(swapchain), _) => Ok(unsafe { swapchain.GetBuffer(0)? }),
            (None, Some(texture)) => Ok(texture.clone()),
            (None, None) => Err("a target with no texture".into()),
        }
    }
}

impl Surface {
    pub fn new(device: &ID3D11Device, size: [u32; 2], format: DXGI_FORMAT) -> Result<Self, Error> {
        let bind = D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0;
        let page = Page::with_bind(device, size, format, bind as u32)?;
        let mut target = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe { device.CreateRenderTargetView(&page.texture, None, Some(&mut target))? };
        Ok(Self {
            page,
            target: target.ok_or("no render target view")?,
        })
    }

    pub fn size(&self) -> [u32; 2] {
        [self.page.width, self.page.height]
    }

    /// The surface as an input that stays bound.
    #[cfg(test)]
    pub(crate) fn view(&self) -> ID3D11ShaderResourceView {
        self.page.view.clone()
    }

    /// The whole surface as the output of a pass.
    pub fn output(&self) -> Output<'_> {
        let [width, height] = self.size();
        Output {
            view: &self.target,
            size: [width, height],
            scissor: [0, 0, width, height],
        }
    }
}

impl Pipelines {
    fn new(device: &ID3D11Device) -> Result<Self, Error> {
        let instance = D3D11_INPUT_PER_INSTANCE_DATA;
        let vectors = |count: u32| {
            (0..count)
                .map(|i| (DXGI_FORMAT_R32G32B32A32_FLOAT, 0, i * 16))
                .collect::<Vec<Input>>()
        };
        Ok(Self {
            primitive: pipeline!(device, "primitive", instance, &vectors(10))?,
            text: pipeline!(device, "text", instance, &vectors(4))?,
            rare: Default::default(),
        })
    }

    /// Makes the pipeline the first time it is asked for.
    fn rare(&self, device: &ID3D11Device, which: Rare) -> Result<&Pipeline, Error> {
        let slot = self.rare.get(which as usize).ok_or("no such pipeline")?;
        if let Some(made) = slot.get() {
            return Ok(made);
        }
        let made = Self::make(device, which)?;
        Ok(slot.get_or_init(|| made))
    }

    fn make(device: &ID3D11Device, which: Rare) -> Result<Pipeline, Error> {
        const F1: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
        const F2: DXGI_FORMAT = DXGI_FORMAT_R32G32_FLOAT;
        const F3: DXGI_FORMAT = DXGI_FORMAT_R32G32B32_FLOAT;
        const F4: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
        const RGBA: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
        let instance = D3D11_INPUT_PER_INSTANCE_DATA;
        let vertex = D3D11_INPUT_PER_VERTEX_DATA;
        let fill = [
            (F2, 0, 0),
            (F2, 0, 8),
            (F1, 0, 16),
            (F3, 0, 20),
            (F3, 0, 32),
        ];
        // Segment i reads vertices i to i + 3 of one buffer, bound in four
        // slots a vertex apart.
        let stroke = [(F3, 0, 0), (F3, 1, 0), (F3, 2, 0), (F3, 3, 0)];
        let points = [(F2, 0, 0), (F1, 0, 8), (RGBA, 0, 12)];
        let rects = [(F4, 0, 0), (RGBA, 0, 16), (F1, 0, 20)];
        let segments = [(F4, 0, 0), (RGBA, 0, 16)];
        let mesh = [(F2, 0, 0), (RGBA, 0, 8)];
        match which {
            Rare::Texture => pipeline!(device, "texture", instance, &[]),
            Rare::VectorFill => pipeline!(device, "vector-fill", vertex, &fill),
            Rare::VectorStroke => pipeline!(device, "vector-stroke", instance, &stroke),
            Rare::VectorPoints => pipeline!(device, "vector-points", instance, &points),
            Rare::VectorRects => pipeline!(device, "vector-rects", instance, &rects),
            Rare::VectorSegments => pipeline!(device, "vector-segments", instance, &segments),
            Rare::VectorMesh => pipeline!(device, "vector-mesh", vertex, &mesh),
            Rare::Material => pipeline!(device, "material", instance, &[]),
            Rare::MaterialBlur => pipeline!(device, "material-blur", instance, &[]),
            Rare::Present => pipeline!(device, "present", instance, &[]),
            Rare::Group => pipeline!(device, "group", instance, &[]),
        }
    }
}

impl Pipeline {
    /// Shaders whose inputs `LOC0..` are `inputs`.
    fn new(
        device: &ID3D11Device,
        vertex_code: &[u8],
        pixel_code: &[u8],
        class: D3D11_INPUT_CLASSIFICATION,
        inputs: &[Input],
    ) -> Result<Self, Error> {
        let mut vertex = None;
        let mut pixel = None;
        let mut layout = None;
        let per_instance = class == D3D11_INPUT_PER_INSTANCE_DATA;
        let elements: Vec<D3D11_INPUT_ELEMENT_DESC> = (0u32..)
            .zip(inputs)
            .map(
                |(index, &(format, slot, offset))| D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(c"LOC".as_ptr().cast()),
                    SemanticIndex: index,
                    Format: format,
                    InputSlot: slot,
                    AlignedByteOffset: offset,
                    InputSlotClass: class,
                    InstanceDataStepRate: u32::from(per_instance),
                },
            )
            .collect();
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            device.CreateVertexShader(vertex_code, None, Some(&mut vertex))?;
            device.CreatePixelShader(pixel_code, None, Some(&mut pixel))?;
            if !elements.is_empty() {
                device.CreateInputLayout(&elements, vertex_code, Some(&mut layout))?;
            }
        }
        Ok(Self {
            vertex: vertex.ok_or("no vertex shader")?,
            pixel: pixel.ok_or("no pixel shader")?,
            layout,
        })
    }
}

impl Instances {
    fn new() -> Self {
        Self {
            buffer: None,
            capacity: 0,
        }
    }

    fn write(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        parts: [&[u8]; 2],
    ) -> Result<(), Error> {
        let length: usize = parts.iter().map(|p| p.len()).sum();
        if length == 0 {
            return Ok(());
        }
        if self.capacity < length {
            let capacity = length.next_power_of_two().max(64 * 1024);
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: capacity as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            self.buffer = None;
            // SAFETY: COM calls on live interfaces; every descriptor, slice and out
            // pointer passed outlives the call.
            unsafe { device.CreateBuffer(&desc, None, Some(&mut self.buffer))? };
            self.capacity = capacity;
        }
        let buffer = self.buffer.as_ref().ok_or("no instance buffer")?;
        write_buffer(context, buffer, &parts)
    }
}

impl Page {
    pub fn new(
        device: &ID3D11Device,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> Result<Self, Error> {
        let bind = D3D11_BIND_SHADER_RESOURCE.0 as u32;
        Self::with_bind(device, [width, height], format, bind)
    }

    fn with_bind(
        device: &ID3D11Device,
        [width, height]: [u32; 2],
        format: DXGI_FORMAT,
        bind: u32,
    ) -> Result<Self, Error> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind,
            ..Default::default()
        };
        let mut texture = None;
        let mut view = None;
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.as_ref().ok_or("no texture")?;
            device.CreateShaderResourceView(texture, None, Some(&mut view))?;
        }
        Ok(Self {
            view: view.ok_or("no texture view")?,
            texture: texture.ok_or("no texture")?,
            width,
            height,
        })
    }

    /// Rows `start..end` of `pixels` (`texel` bytes a pixel, full width).
    fn write_rows(
        &self,
        context: &ID3D11DeviceContext,
        pixels: &[u8],
        texel: u32,
        start: u32,
        end: u32,
    ) {
        let pitch = self.width * texel;
        let end = end.min(self.height);
        let Some(rows) = pixels.get((start * pitch) as usize..(end * pitch) as usize) else {
            return;
        };
        if rows.is_empty() {
            return;
        }
        let region = D3D11_BOX {
            left: 0,
            top: start,
            front: 0,
            right: self.width,
            bottom: end,
            back: 1,
        };
        // SAFETY: COM calls on live interfaces; every descriptor, slice and out
        // pointer passed outlives the call.
        unsafe {
            context.UpdateSubresource(
                &self.texture,
                0,
                Some(&region),
                rows.as_ptr().cast(),
                pitch,
                0,
            );
        }
    }
}

fn rect([x, y, width, height]: [u32; 4]) -> RECT {
    RECT {
        left: x as i32,
        top: y as i32,
        right: (x + width) as i32,
        bottom: (y + height) as i32,
    }
}

fn write_buffer(
    context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    parts: &[&[u8]],
) -> Result<(), Error> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: a buffer mapped with WRITE_DISCARD is writable for its whole
    // width, and callers never pass more bytes than that.
    unsafe {
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        let mut to = mapped.pData.cast::<u8>();
        for part in parts {
            std::ptr::copy_nonoverlapping(part.as_ptr(), to, part.len());
            to = to.add(part.len());
        }
        context.Unmap(buffer, 0);
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{Content, Frame, Layer};
    use iron_engine_core::scene::instance::GpuPrimitiveInstance;

    #[test]
    fn a_driver_version_reads_as_windows_shows_it() {
        assert_eq!(version_text(0x0020_0000_000F_17CE), "32.0.15.6094");
        let Ok(gpu) = Gpu::new() else { return };
        if gpu.adapter().software {
            return;
        }
        let parts: Vec<_> = gpu.driver_version().split('.').collect();
        assert_eq!(parts.len(), 4, "{parts:?}");
        assert!(parts.iter().all(|p| p.parse::<u16>().is_ok()), "{parts:?}");
    }

    /// Light is kept above white in extended range, with white at the level of
    /// the display; a capture shows the interface as in standard range.
    /// A machine without Direct3D 11 fails the test; only
    /// `IRON_ALLOW_NO_GPU=1` lets it be skipped, with a printed reason.
    #[test]
    fn extended_range_keeps_what_is_brighter_than_white() {
        let mut gpu = match Gpu::new() {
            Ok(gpu) => gpu,
            Err(reason) => {
                assert!(
                    std::env::var_os("IRON_ALLOW_NO_GPU").is_some(),
                    "no GPU: {reason}"
                );
                eprintln!("SKIPPED (no GPU): {reason}");
                return;
            }
        };
        let quad = |x: f32, color: [f32; 4]| GpuPrimitiveInstance {
            bounds: [x, 0.0, 8.0, 8.0],
            bg_color: color,
            ..Default::default()
        };
        // White, gray, and white with as much light again on it.
        let light = quad(16.0, [1.0; 4]);
        let primitives = [
            quad(0.0, [1.0; 4]),
            quad(8.0, [0.25, 0.25, 0.25, 1.0]),
            light,
            GpuPrimitiveInstance {
                bg_color: [2.0, 2.0, 2.0, 0.5],
                ..light
            },
        ];
        let mut draw = |white: Option<f32>| {
            let mut target = gpu.open_offscreen([24, 8], white).expect("a target");
            let frame = Frame {
                content: Content::Layers([
                    Layer {
                        primitives: &primitives,
                        text: &[],
                    },
                    Layer {
                        primitives: &[],
                        text: &[],
                    },
                ]),
                clear: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
                composed: false,
            };
            gpu.draw(&mut target, &frame).expect("a frame");
            let rows = gpu.read_rows(&target).expect("its bytes");
            (rows, gpu.read_pixels(&target).expect("its pixels"))
        };
        let (rows, shown) = draw(Some(2.5));
        let red = |x: usize| {
            let at = (4 * 24 + x) * 8;
            half_pixel(rows[at..at + 8].try_into().expect("a pixel"))[0]
        };
        for (x, want) in [(4, 2.5), (12, 0.625), (20, 3.75)] {
            assert!((red(x) - want).abs() < 0.01, "{x}: {}", red(x));
        }
        let (_, standard) = draw(None);
        let apart = shown.iter().zip(&standard).map(|(a, b)| a.abs_diff(*b));
        assert!(apart.max() <= Some(1));
    }
}
