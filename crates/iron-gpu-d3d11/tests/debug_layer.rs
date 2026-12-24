//! Both renderers under the debug layer of Direct3D, which checks every call:
//! no warning and no error in anything they draw, in a window or off the
//! screen. Windows brings the layer with its optional feature "Graphics
//! Tools"; without it these tests say `SKIPPED (no debug layer)`.
//!
//! `IRON_GRAPHICS_DEBUG=1` puts the layer under the other tests of the crate
//! too (`support/layer.rs`): every page of the gallery is drawn with it then.
#![cfg(windows)]
#![allow(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Test code: an out-of-range index fails the test.
#![allow(clippy::indexing_slicing)]

use std::sync::{Mutex, MutexGuard, PoisonError};

use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::backend_contract::{PaintKind, Refusal};
use iron_engine_core::scene::box_style::GroupEffects;
use iron_engine_core::scene::material::{GlassOptics, MaterialStyle};
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::scene::texture::TextureHandle;
use iron_engine_core::scene::{EffectShader, ShaderEffect};
use iron_gpu_d3d11::{Content, Frame, Gpu, Layer, Target};
use iron_gpu_wgpu::video_yuv::{Layout, Matrix, PlaneFrame, YuvConverter};
use iron_gpu_wgpu::{
    encode_flat_frame_damaged, read_texture_rgba, FlatDamage, FlatFrame, GpuProfiler,
    PrimitiveRenderer, TextRenderer, WgpuTextureExt,
};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::{
    ID3D12Resource, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_UPLOAD,
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_STATE_COMMON,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
};

mod support;
use support::scenes::*;
use support::{layer, Reference};

/// Held by every test that reads what Direct3D 12 or DXGI says: it is about the
/// whole program.
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Says that this machine cannot test it.
fn skipped() {
    println!(
        "SKIPPED (no debug layer): turn on \"Graphics Tools\", an optional feature of Windows"
    );
}

/// Clear glass with its optics.
fn glass() -> PaintCommand {
    PaintCommand::Material {
        rect: LayoutRect::new(250.0, 40.0, 170.0, 80.0),
        clip: ALL,
        style: MaterialStyle {
            radius: 0.0,
            corner_radius: 40.0,
            glass: GlassOptics {
                lens: 20.0,
                specular: 0.7,
                adaptive: 1.0,
                ..Default::default()
            },
            ..Default::default()
        },
        union: None,
    }
}

/// Every kind of command, alone and all together, then the plain scene again:
/// what one frame leaves bound meets every other.
fn frames() -> Vec<Vec<PaintCommand>> {
    let kinds = PaintKind::ALL.map(sample);
    let mut frames: Vec<_> = kinds.iter().map(|k| vec![backdrop(), k.clone()]).collect();
    let mut all = vec![backdrop()];
    all.extend(kinds.clone());
    all.push(glass());
    // Groups inside groups, with materials and images in them.
    all.push(transform(
        rotated(9.0, 0.8, 40.0, 30.0),
        0.7,
        kinds.to_vec(),
    ));
    frames.push(all);
    frames.push(vec![backdrop(), card()]);
    frames.push(Vec::new());
    frames
}

/// Draws `frames` on `target`, composed and straight, at two scales.
fn draw_all(gpu: &mut Gpu, target: &mut Target) {
    for commands in &frames() {
        for (scale, composed) in [(1.0, false), (1.5, true)] {
            let frame = Frame {
                content: Content::Commands(commands),
                clear: CLEAR,
                scale,
                composed,
            };
            gpu.draw(target, &frame).unwrap();
            gpu.read_pixels(target).unwrap();
            gpu.present(target).unwrap();
            layer::none(&layer::complaints(gpu));
        }
    }
}

#[test]
fn direct3d_11_draws_everything_off_the_screen() {
    let Some(mut gpu) = Gpu::with_debug_layer().unwrap() else {
        return skipped();
    };
    for size in [SIZE, [1, 1], [1023, 17]] {
        let mut target = gpu.offscreen(size).unwrap();
        draw_all(&mut gpu, &mut target);
        target.release_surfaces(false);
        target.release_surfaces(true);
        gpu.release_idle_capacity();
        gpu.collect_freed();
        draw_all(&mut gpu, &mut target);
    }
    let PaintCommand::Paint { primitives, text } = backdrop() else {
        panic!("the backdrop is plain paint");
    };
    let mut target = gpu.offscreen(SIZE).unwrap();
    let base = Layer {
        primitives: &primitives,
        text: &text,
    };
    let frame = Frame {
        content: Content::Layers([base; 2]),
        clear: CLEAR,
        scale: 1.0,
        composed: false,
    };
    gpu.draw(&mut target, &frame).unwrap();
    // An image that changes, with the size kept and with another.
    let texture = TextureHandle::create(8, 8, vec![90; 8 * 8 * 4]).unwrap();
    for (side, value) in [(8, 90), (8, 200), (16, 30)] {
        let pixels = vec![value; side * side * 4];
        texture.update(side as u32, side as u32, pixels).unwrap();
        let commands = [backdrop(), image(texture)];
        let frame = Frame {
            content: Content::Commands(&commands),
            ..frame
        };
        let stats = gpu.draw(&mut target, &frame).unwrap();
        assert_eq!(stats.textures, 1);
    }
    texture.release();
    drop(target);
    gpu.collect_freed();
    layer::none(&layer::complaints(&gpu));
}

/// A window nobody sees.
struct Window(HWND);

impl Window {
    fn new() -> Self {
        // SAFETY: a system class, no parent and no data of ours.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("debug layer"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                640,
                480,
                None,
                None,
                None,
                None,
            )
        };
        Self(window.unwrap())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made by this thread and destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[test]
fn direct3d_11_draws_in_a_window_that_changes_size() {
    let Some(mut gpu) = Gpu::with_debug_layer().unwrap() else {
        return skipped();
    };
    // Plain, see-through, extended range, and both.
    let _alone = alone();
    layer::of_swapchains().expect("a queue of DXGI");
    for kind in 0..4 {
        let window = Window::new();
        let at = window.0 .0 as isize;
        let mut target = match kind {
            0 => gpu.target(at, SIZE, 1),
            1 => gpu.see_through_target(at, SIZE, 2),
            _ => gpu.extended_target(at, SIZE, 1, kind == 3, 2.5),
        }
        .unwrap();
        draw_all(&mut gpu, &mut target);
        for size in [[800, 600], [1, 1], [300, 700]] {
            gpu.resize(&mut target, size).unwrap();
            draw_all(&mut gpu, &mut target);
        }
        drop(target);
        gpu.collect_freed();
        layer::none(&layer::complaints(&gpu));
        layer::none(&layer::of_swapchains().unwrap());
    }
}

#[test]
fn direct3d_12_draws_everything() {
    let _alone = alone();
    let Some(mut reference) = Reference::with_debug_layer(SIZE) else {
        return skipped();
    };
    let mut frames = frames();
    // What only this renderer draws.
    let texture = reference.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 32,
            height: 24,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let of_the_app = TextureHandle::from_wgpu(view, [32, 24], texture.format()).unwrap();
    let shader = EffectShader::new(
        "fn effect(at: vec2<f32>) -> vec4<f32> { return layer(at + vec2<f32>(value(0))); }",
    );
    let effect = PaintCommand::Effects {
        rect: LayoutRect::new(60.0, 50.0, 180.0, 110.0),
        effects: std::sync::Arc::new(GroupEffects {
            shader: Some(ShaderEffect::new(&shader).with_values(&[3.0])),
            ..Default::default()
        }),
        commands: vec![card()],
    };
    frames.push(vec![
        backdrop(),
        refused(Refusal::VectorLayers),
        image(of_the_app),
        effect,
    ]);
    let (device, queue) = (reference.device.clone(), reference.queue.clone());
    reference
        .renderer
        .enable_gpu_profiling(&device, &queue, 2)
        .unwrap();
    for size in [SIZE, [1023, 17], [1, 1], [800, 600]] {
        reference.resize(size);
        for commands in &frames {
            for scale in [1.0, 1.5] {
                reference.draw(commands, CLEAR, scale);
            }
        }
        reference.renderer.release_idle_scratch();
        reference.renderer.release_material_scratch();
        reference.check();
    }
    assert_eq!(shader.error(), None);
    of_the_app.release();
}

/// The tests above would pass if nothing listened: a wrong call to Direct3D 12
/// and one to DXGI are heard. `src/debug_layer.rs` tests the same for Direct3D 11.
#[test]
fn misuse_is_heard() {
    let _alone = alone();
    let Some(reference) = Reference::with_debug_layer(SIZE) else {
        return skipped();
    };
    let said = reference.said.as_ref().unwrap();
    assert_eq!(said.complaints(), [""; 0]);
    // SAFETY: the device is only read, and outlives the borrow.
    let raw = unsafe { reference.device.as_hal::<wgpu::hal::api::Dx12>() }.unwrap();
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_UPLOAD,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 16,
        Height: 16,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    let mut texture: Option<ID3D12Resource> = None;
    // SAFETY: a COM call on a live interface; every pointer outlives it. A
    // texture may not be in memory for uploads: the call makes nothing.
    let made = unsafe {
        raw.raw_device().CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut texture,
        )
    };
    assert!(made.is_err());
    let heard = said.complaints();
    assert!(
        heard.len() == 1 && heard[0].starts_with("Direct3D 12 Error #638: "),
        "{heard:?}"
    );

    layer::of_swapchains().expect("a queue of DXGI");
    let gpu = Gpu::with_debug_layer().unwrap().expect("the layer");
    assert!(gpu.target(1, SIZE, 1).is_err(), "1 is not a window");
    let heard = layer::of_swapchains().unwrap();
    assert!(
        heard.iter().any(|m| m.starts_with("DXGI Warning #65: ")),
        "{heard:?}"
    );
}

/// The frame of a scene without effects, drawn in part when little changes, and
/// what is around it: the times of the card, the pixels read back.
#[test]
fn direct3d_12_draws_flat_frames_in_part() {
    let _alone = alone();
    let Some(reference) = Reference::with_debug_layer(SIZE) else {
        return skipped();
    };
    let (device, queue) = (&reference.device, &reference.queue);
    let PaintCommand::Paint { primitives, text } = backdrop() else {
        panic!("the backdrop is plain paint");
    };
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let mut shapes = PrimitiveRenderer::new(device, format);
    let mut glyphs = TextRenderer::new(device, format);
    let mut damage = FlatDamage::new();
    let profiler = GpuProfiler::new(device, queue, 2).unwrap();
    for size in [SIZE, [800, 600]] {
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut partial = 0;
        for step in 0..6u8 {
            let mut now = primitives.clone();
            now.push(quad(
                [200.0, 200.0, 20.0, 20.0],
                [f32::from(step) / 6.0; 4],
                4.0,
            ));
            damage.set_show_damage(step == 5);
            let mut encoder = device.create_command_encoder(&Default::default());
            let frame = FlatFrame {
                device,
                queue,
                encoder: &mut encoder,
                view: &output.create_view(&Default::default()),
                width: size[0],
                height: size[1],
                scale_factor: 1.0,
                clear_color: wgpu::Color::WHITE,
                instances: &now,
                text: &text,
                overlay_instances: &[],
                overlay_text: &[label("Overlay", 40.0, 40.0, 14)],
            };
            let glyphs = Some(&mut glyphs);
            let timed = Some(&profiler);
            let stats =
                encode_flat_frame_damaged(frame, &output, &mut damage, &mut shapes, glyphs, timed);
            partial += usize::from(stats.partial_repaint);
            queue.submit([encoder.finish()]);
            let image = read_texture_rgba(device, queue, &output, [3, 5, 101, 7], true).unwrap();
            assert_eq!(image.width, 101);
            reference.check();
        }
        assert!(partial >= 3, "{partial} partial frames");
    }
    shapes.release_idle_capacity(device);
    assert!(profiler.is_supported() && !profiler.drain_samples().is_empty());
    reference.check();
}

#[test]
fn direct3d_12_converts_video() {
    let _alone = alone();
    let Some(reference) = Reference::with_debug_layer([64, 32]) else {
        return skipped();
    };
    let (device, queue) = (&reference.device, &reference.queue);
    let mut converter = YuvConverter::new(device, reference.output.format());
    let data = [128; 64 * 32 * 3 / 2];
    for layout in [Layout::Nv12, Layout::I420] {
        for (width, height) in [(64, 32), (30, 18), (64, 32)] {
            let frame = PlaneFrame {
                data: &data,
                layout,
                stride: 64,
                slice_height: 32,
                left: 0,
                top: 0,
                width,
                height,
                matrix: Matrix::Bt709,
                full_range: false,
            };
            converter.upload(device, queue, &frame).unwrap();
            let mut encoder = device.create_command_encoder(&Default::default());
            let view = reference.output.create_view(&Default::default());
            converter.draw(&mut encoder, &view);
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            reference.check();
        }
    }
}

#[test]
fn direct3d_12_draws_in_a_window_that_changes_size() {
    let _alone = alone();
    let window = Window::new();
    let instance = support::direct3d_12(true);
    let handle = std::num::NonZeroIsize::new(window.0 .0 as isize).unwrap();
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(wgpu::rwh::WindowsDisplayHandle::new().into()),
        raw_window_handle: wgpu::rwh::Win32WindowHandle::new(handle).into(),
    };
    // SAFETY: the window lives longer than the surface, declared after it.
    let surface = unsafe { instance.create_surface_unsafe(target) }.unwrap();
    let Some(mut reference) = Reference::with_debug_layer_on(&instance, SIZE) else {
        return skipped();
    };
    layer::of_swapchains().expect("a queue of DXGI");
    let (device, queue) = (reference.device.clone(), reference.queue.clone());
    let frames = frames();
    for [width, height] in [SIZE, [800, 600], [1, 1], [300, 700]] {
        surface.configure(
            &device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: reference.output.format(),
                width,
                height,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 1,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: Vec::new(),
                color_space: Default::default(),
            },
        );
        reference.resize([width, height]);
        for commands in &frames {
            let wgpu::CurrentSurfaceTexture::Success(shown) = surface.get_current_texture() else {
                panic!("no texture to draw to");
            };
            let mut encoder = device.create_command_encoder(&Default::default());
            let view = shown.texture.create_view(&Default::default());
            reference.encode(&mut encoder, &view, commands, CLEAR, 1.0);
            queue.submit([encoder.finish()]);
            queue.present(shown);
            reference.check();
        }
    }
    drop(surface);
    layer::none(&layer::of_swapchains().unwrap());
}
