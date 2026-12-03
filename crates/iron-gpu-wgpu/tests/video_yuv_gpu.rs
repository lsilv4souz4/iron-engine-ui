//! Real conversion on the GPU, compared with the CPU reference. With no
//! adapter available, the tests pass without doing anything.
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_gpu_wgpu::video_yuv::{
    yuv_to_rgb, ChromaSiting, Layout, Matrix, PlaneFrame, YuvConverter,
};
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
            .ok()?;
    let (device, queue) =
        iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default()))
            .ok()?;
    Some(Gpu { device, queue })
}

/// Converts `frame` into an `Rgba8Unorm` target of `width × height` and returns the pixels.
fn convert(gpu: &Gpu, frame: &PlaneFrame<'_>, width: u32, height: u32) -> Res<Vec<[u8; 4]>> {
    convert_sited(gpu, frame, width, height, ChromaSiting::default())
}

fn convert_sited(
    gpu: &Gpu,
    frame: &PlaneFrame<'_>,
    width: u32,
    height: u32,
    siting: ChromaSiting,
) -> Res<Vec<[u8; 4]>> {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut converter = YuvConverter::new(&gpu.device, format);
    converter.set_chroma_siting(siting);
    converter.upload(&gpu.device, &gpu.queue, frame)?;
    let pitch = 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(pitch * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    converter.draw(&mut encoder, &view);
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(15)),
    })?;
    rx.recv_timeout(Duration::from_secs(15))??;
    let bytes = buffer.slice(..).get_mapped_range()?.to_vec();
    buffer.unmap();
    let mut pixels = Vec::new();
    for row in 0..height as usize {
        let line = &bytes[row * pitch as usize..][..width as usize * 4];
        pixels.extend(line.as_chunks::<4>().0.iter().copied());
    }
    Ok(pixels)
}

fn close(a: [u8; 4], b: [u8; 3]) -> bool {
    a[..3].iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3) && a[3] == 255
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn solid_nv12_red_matches_the_cpu_reference() -> Res<()> {
    let Some(gpu) = gpu() else {
        return Ok(());
    };
    // 8 × 4 visible in a buffer of 16 bytes per row (stride larger than the width).
    let (stride, rows) = (16, 4);
    let mut data = vec![81u8; stride * rows];
    data.extend(std::iter::repeat_n([90u8, 240], stride / 2 * rows / 2).flatten());
    let frame = PlaneFrame {
        data: &data,
        layout: Layout::Nv12,
        stride,
        slice_height: rows,
        left: 0,
        top: 0,
        width: 8,
        height: 4,
        matrix: Matrix::Bt601,
        full_range: false,
    };
    let expected = yuv_to_rgb(81, 90, 240, Matrix::Bt601, false);
    let pixels = convert(&gpu, &frame, 8, 4)?;
    assert!(pixels.iter().all(|&p| close(p, expected)), "{pixels:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn i420_luma_halves_and_scaling_down_keep_their_greys() -> Res<()> {
    let Some(gpu) = gpu() else {
        return Ok(());
    };
    // Left half Y 60, right half Y 200, neutral chroma; crop of 2 columns on the left.
    let (stride, rows) = (12, 4);
    let mut data = Vec::new();
    for _ in 0..rows {
        data.extend([0u8; 2]);
        data.extend([60u8; 4]);
        data.extend([200u8; 4]);
        data.extend([0u8; 2]);
    }
    data.extend(vec![128u8; 2 * (stride / 2) * (rows / 2)]);
    let frame = PlaneFrame {
        data: &data,
        layout: Layout::I420,
        stride,
        slice_height: rows,
        left: 2,
        top: 0,
        width: 8,
        height: 4,
        matrix: Matrix::Bt709,
        full_range: false,
    };
    let dark = yuv_to_rgb(60, 128, 128, Matrix::Bt709, false);
    let light = yuv_to_rgb(200, 128, 128, Matrix::Bt709, false);
    let pixels = convert(&gpu, &frame, 8, 4)?;
    for row in pixels.as_chunks::<8>().0 {
        assert!(row[..3].iter().all(|&p| close(p, dark)), "{row:?}");
        assert!(row[5..].iter().all(|&p| close(p, light)), "{row:?}");
    }
    // Reduced to half, each side keeps its own gray at the center.
    let half = convert(&gpu, &frame, 4, 2)?;
    assert!(close(half[0], dark) && close(half[3], light), "{half:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn broken_frames_are_refused_before_touching_the_gpu() -> Res<()> {
    let Some(gpu) = gpu() else {
        return Ok(());
    };
    let data = [0u8; 10];
    let frame = PlaneFrame {
        data: &data,
        layout: Layout::Nv12,
        stride: 8,
        slice_height: 4,
        left: 0,
        top: 0,
        width: 8,
        height: 4,
        matrix: Matrix::Bt601,
        full_range: false,
    };
    let mut converter = YuvConverter::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    assert!(converter.upload(&gpu.device, &gpu.queue, &frame).is_err());
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn chroma_siting_left_moves_the_colour_a_quarter_chroma_texel() -> Res<()> {
    let Some(gpu) = gpu() else {
        return Ok(());
    };
    // Constant luma; U as a step: chroma columns 128, 128, 240, 240.
    let (stride, rows) = (8, 2);
    let mut data = vec![128u8; stride * rows];
    data.extend([128u8, 128, 240, 240]);
    data.extend([128u8; 4]);
    let frame = PlaneFrame {
        data: &data,
        layout: Layout::I420,
        stride,
        slice_height: rows,
        left: 0,
        top: 0,
        width: 8,
        height: 2,
        matrix: Matrix::Bt601,
        full_range: true,
    };
    let with_u = |u: u8| yuv_to_rgb(128, u, 128, Matrix::Bt601, true);
    // Centered (before): luma 3 and 4 sit at 1/4 and 3/4 of the step.
    let center = convert_sited(&gpu, &frame, 8, 2, ChromaSiting::Center)?;
    assert!(close(center[3], with_u(156)), "{center:?}");
    assert!(close(center[4], with_u(212)), "{center:?}");
    // Left (the default now): luma 4 is sample 2 itself; luma 3 is the middle.
    for siting in [
        ChromaSiting::default(),
        ChromaSiting::Left,
        ChromaSiting::TopLeft,
    ] {
        let left = convert_sited(&gpu, &frame, 8, 2, siting)?;
        assert!(close(left[3], with_u(184)), "{siting:?} {left:?}");
        assert!(close(left[4], with_u(240)), "{siting:?} {left:?}");
        assert!(close(left[0], with_u(128)), "{siting:?} {left:?}");
    }
    Ok(())
}
