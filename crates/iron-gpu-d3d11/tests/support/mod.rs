//! The two renderers on textures of one size, and the comparison.
#![allow(dead_code)] // Each test crate uses its part.

pub mod layer;
pub mod scenes;

use std::future::Future;
use std::task::{Context, Poll, Waker};

use iron_engine_core::scene::paint::PaintCommand;
use iron_gpu_d3d11::{Frame, Gpu, Stats, Target};
use iron_gpu_wgpu::{OrderedFrame, OrderedRenderer};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}

/// The product's ordered renderer.
pub struct Reference {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub output: wgpu::Texture,
    pub renderer: OrderedRenderer,
    /// What the debug layer says, when the device has it.
    pub said: Option<layer::Queue>,
}

/// A texture the frames are drawn to and copied from.
fn output(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Direct3D 12, the product's wgpu backend on Windows. Vulkan rasterizes a few
/// edge pixels differently, in the product too.
///
/// The debug layer only comes when it is asked for: a debug build of wgpu turns
/// it on by itself, and these tests would pay for it without reading it.
pub fn direct3d_12(debug: bool) -> wgpu::Instance {
    let mut backend = wgpu::InstanceDescriptor::new_without_display_handle();
    backend.backends = wgpu::Backends::DX12;
    backend.flags = match debug {
        true => wgpu::InstanceFlags::debugging(),
        false => wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL,
    };
    if debug {
        layer::print_errors();
    }
    wgpu::Instance::new(backend)
}

impl Reference {
    pub fn new(size: [u32; 2]) -> Self {
        let debug = layer::asked();
        let made = Self::on(&direct3d_12(debug), size, debug);
        assert!(
            !debug || made.said.is_some(),
            "Direct3D 12 has no debug layer"
        );
        made
    }

    /// With the debug layer; `None` when Windows has none.
    pub fn with_debug_layer(size: [u32; 2]) -> Option<Self> {
        Self::with_debug_layer_on(&direct3d_12(true), size)
    }

    /// The same, for a surface of `instance`.
    pub fn with_debug_layer_on(instance: &wgpu::Instance, size: [u32; 2]) -> Option<Self> {
        let made = Self::on(instance, size, true);
        made.said.is_some().then_some(made)
    }

    fn on(instance: &wgpu::Instance, size: [u32; 2], debug: bool) -> Self {
        let adapter = block_on(instance.request_adapter(&Default::default())).unwrap();
        // As the host does when it measures its passes.
        let timing = match debug {
            true => wgpu::Features::TIMESTAMP_QUERY,
            false => wgpu::Features::empty(),
        };
        let required_features = adapter.features() & timing;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features,
            ..Default::default()
        }))
        .unwrap();
        let said = debug.then(|| layer::Queue::of(&device)).flatten();
        let output = output(&device, size);
        let renderer = OrderedRenderer::new(&device, FORMAT, size, 256 << 20).unwrap();
        assert_eq!(
            renderer.intermediate_format(),
            Some(wgpu::TextureFormat::Rgba16Float),
            "Direct3D 11 composes in half float"
        );
        Self {
            device,
            queue,
            output,
            renderer,
            said,
        }
    }

    pub fn resize(&mut self, size: [u32; 2]) {
        self.output = output(&self.device, size);
        self.renderer.resize(&self.device, size).unwrap();
    }

    /// Fails with what the debug layer said since the last call.
    pub fn check(&self) {
        if let Some(said) = &self.said {
            layer::none(&said.complaints());
        }
    }

    /// Records a frame of the size of `self.output` on `view`.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        commands: &[PaintCommand],
        clear: [f32; 4],
        scale: f32,
    ) {
        let size = self.output.size();
        let [r, g, b, a] = clear.map(f64::from);
        self.renderer
            .render(OrderedFrame {
                device: &self.device,
                queue: &self.queue,
                encoder,
                output: view,
                size: [size.width, size.height],
                scale,
                clear: wgpu::Color { r, g, b, a },
                commands,
            })
            .unwrap();
    }

    pub fn draw(&mut self, commands: &[PaintCommand], clear: [f32; 4], scale: f32) -> Vec<u8> {
        let size = self.output.size();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let view = self.output.create_view(&Default::default());
        self.encode(&mut encoder, &view, commands, clear, scale);
        let row = size.width * 4;
        let pitch = row.div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(pitch * size.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let mapped = buffer.slice(..).get_mapped_range().unwrap();
        self.check();
        mapped
            .chunks(pitch as usize)
            .flat_map(|line| line[..row as usize].to_vec())
            .collect()
    }
}

/// The Direct3D 11 device, with the debug layer when it is asked for.
pub fn gpu() -> Gpu {
    if layer::asked() {
        let gpu = Gpu::with_debug_layer().unwrap();
        return gpu.expect("Direct3D 11 has no debug layer");
    }
    Gpu::new().unwrap()
}

/// The Direct3D 11 renderer.
pub struct Direct {
    gpu: Gpu,
    target: Target,
}

impl Direct {
    pub fn new(size: [u32; 2]) -> Self {
        let gpu = gpu();
        let target = gpu.offscreen(size).unwrap();
        Self { gpu, target }
    }

    pub fn draw(&mut self, frame: &Frame<'_>) -> (Vec<u8>, Stats) {
        let mut once = || {
            let stats = self.gpu.draw(&mut self.target, frame).unwrap();
            (self.gpu.read_pixels(&self.target).unwrap(), stats)
        };
        let first = once();
        // A second frame uses what the first one kept.
        assert!(first.0 == once().0, "the second frame differs");
        layer::none(&layer::complaints(&self.gpu));
        first
    }
}

/// Largest channel difference, and how many pixels differ by more than 2.
pub fn difference(a: &[u8], b: &[u8]) -> (u8, usize) {
    assert_eq!(a.len(), b.len());
    let mut largest = 0;
    let mut pixels = 0;
    for (i, (a, b)) in a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .enumerate()
    {
        let worst = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
        if worst > 2 && std::env::var_os("IRON_PARITY_LIST").is_some() {
            println!("pixel {i}: {a:?} {b:?}");
        }
        largest = largest.max(worst);
        pixels += usize::from(worst > 2);
    }
    (largest, pixels)
}
