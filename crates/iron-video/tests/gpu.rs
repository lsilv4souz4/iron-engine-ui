//! The YCbCr pass on a real Vulkan device: NV12 planes go through the same
//! conversion the decoder buffers use, and wgpu samples the result. The
//! colours are compared with the CPU reference of `iron_gpu_wgpu::video_yuv`. Without
//! a Vulkan adapter with the YCbCr sampler the tests fail, unless
//! `IRON_ALLOW_NO_VULKAN` is set.
#![allow(clippy::indexing_slicing)]

use iron_gpu_wgpu::video_yuv::yuv_to_rgb;
use iron_video::{request_device, Color, Matrix, Nv12, VideoError, VideoFrames};
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

/// A missing Vulkan device is a failure, so a machine without one cannot pass
/// these tests without running them. Only `IRON_ALLOW_NO_VULKAN=1` lets them
/// be skipped: the skip is printed with its reason (run with `--nocapture`).
fn missing(reason: String) -> Res<()> {
    if std::env::var_os("IRON_ALLOW_NO_VULKAN").is_some() {
        eprintln!("SKIPPED (no Vulkan): {reason}");
        Ok(())
    } else {
        Err(reason.into())
    }
}

fn gpu() -> Res<Option<Gpu>> {
    iron_video::set_enabled(true);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = match iron_engine_runtime::conductor::block_on(
        instance.request_adapter(&Default::default()),
    ) {
        Ok(adapter) => adapter,
        Err(e) => {
            missing(format!("no Vulkan adapter: {e}"))?;
            return Ok(None);
        }
    };
    match iron_engine_runtime::conductor::block_on(request_device(&adapter, &Default::default())) {
        Ok((device, queue)) => Ok(Some(Gpu { device, queue })),
        Err(e) => {
            missing(format!("the Vulkan device did not open: {e}"))?;
            Ok(None)
        }
    }
}

const BLIT: &str = r"
@group(0) @binding(0) var frame: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(frame, vec2<i32>(p.xy), 0);
}
";

/// Samples `texture` with wgpu (as the scene does) into a readable target.
fn read(gpu: &Gpu, texture: &wgpu::Texture) -> Res<Vec<[u8; 4]>> {
    let (width, height) = (texture.width(), texture.height());
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: texture.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });
    let pipeline = gpu
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
    let view = texture.create_view(&Default::default());
    let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    let pitch = (width * 4).div_ceil(256) * 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(pitch * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let target_view = target.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: Default::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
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
        texture.size(),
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

fn convert(gpu: &Gpu, frames: &mut VideoFrames, frame: &Nv12<'_>) -> Res<Vec<[u8; 4]>> {
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let texture = frames.convert_nv12(&mut encoder, frame)?.clone();
    gpu.queue.submit([encoder.finish()]);
    read(gpu, &texture)
}

fn close(a: [u8; 4], b: [u8; 3]) -> bool {
    a[..3].iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3) && a[3] == 255
}

fn frames(gpu: &Gpu) -> Res<Option<VideoFrames>> {
    match VideoFrames::new(&gpu.device, &gpu.queue) {
        Ok(f) => Ok(Some(f)),
        Err(VideoError::Unsupported) => {
            missing("the device has no YCbCr sampler".into())?;
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}

#[test]
fn solid_nv12_matches_the_cpu_reference_in_both_matrices() -> Res<()> {
    let Some(gpu) = gpu()? else {
        return Ok(());
    };
    let Some(mut frames) = frames(&gpu)? else {
        return Ok(());
    };
    for (matrix, full_range) in [
        (Matrix::Bt601, false),
        (Matrix::Bt709, false),
        (Matrix::Bt709, true),
    ] {
        let (w, h) = (16, 8);
        let y = vec![81u8; w * h];
        let uv: Vec<u8> = std::iter::repeat_n([90u8, 240], w * h / 4)
            .flatten()
            .collect();
        let color = Color { matrix, full_range };
        let frame = Nv12::new(w as u32, h as u32, &y, &uv).with_color(color);
        let expected = yuv_to_rgb(81, 90, 240, matrix, full_range);
        let pixels = convert(&gpu, &mut frames, &frame)?;
        assert!(
            pixels.iter().all(|&p| close(p, expected)),
            "{matrix:?} full {full_range}: {expected:?} vs {:?}",
            &pixels[..4]
        );
    }
    Ok(())
}

#[test]
fn halves_keep_their_colours_and_frames_follow_each_other() -> Res<()> {
    let Some(gpu) = gpu()? else {
        return Ok(());
    };
    let Some(mut frames) = frames(&gpu)? else {
        return Ok(());
    };
    let (w, h) = (32usize, 16usize);
    // Left half grey 60, right half grey 200; neutral chroma.
    let y: Vec<u8> = (0..h)
        .flat_map(|_| (0..w).map(|x| if x < w / 2 { 60 } else { 200 }))
        .collect();
    let uv = vec![128u8; w * h / 2];
    // Several frames in a row (each submitted before the next), then the
    // last one is read: the earlier ones are released along the way.
    for _ in 0..10 {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        frames.convert_nv12(&mut encoder, &Nv12::new(w as u32, h as u32, &y, &uv))?;
        gpu.queue.submit([encoder.finish()]);
    }
    let pixels = convert(&gpu, &mut frames, &Nv12::new(w as u32, h as u32, &y, &uv))?;
    let left = yuv_to_rgb(60, 128, 128, Matrix::Bt709, false);
    let right = yuv_to_rgb(200, 128, 128, Matrix::Bt709, false);
    for row in 0..h {
        // Away from the edge, where the luma filter blends the halves.
        assert!(
            close(pixels[row * w + 4], left),
            "{:?}",
            pixels[row * w + 4]
        );
        assert!(
            close(pixels[row * w + w - 4], right),
            "{:?}",
            pixels[row * w + w - 4]
        );
    }
    // A new size makes a new texture of that size.
    let (y2, uv2) = (vec![128u8; 8 * 4], vec![128u8; 8 * 2]);
    let small = convert(&gpu, &mut frames, &Nv12::new(8, 4, &y2, &uv2))?;
    assert_eq!(small.len(), 32);
    Ok(())
}

#[test]
fn a_bad_frame_is_refused_without_touching_the_gpu() -> Res<()> {
    let Some(gpu) = gpu()? else {
        return Ok(());
    };
    let Some(mut frames) = frames(&gpu)? else {
        return Ok(());
    };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let y = vec![0u8; 10];
    assert_eq!(
        frames
            .convert_nv12(&mut encoder, &Nv12::new(4, 4, &y, &y))
            .err(),
        Some(VideoError::BadFrame)
    );
    assert_eq!(
        frames
            .convert_nv12(&mut encoder, &Nv12::new(3, 4, &y, &y))
            .err(),
        Some(VideoError::BadFrame)
    );
    Ok(())
}

#[test]
fn the_device_is_opened_with_the_sampler_on_vulkan() -> Res<()> {
    let Some(gpu) = gpu()? else {
        return Ok(());
    };
    // Every desktop Vulkan 1.1 driver has the YCbCr sampler.
    assert!(VideoFrames::new(&gpu.device, &gpu.queue).is_ok());
    // Hardware buffers exist only on Android: off it the answer is `false`;
    // on Android it is the value the device declares (`IRON_EXPECT_ZERO_COPY`
    // = `1` or `0`), which the harness that runs the phone must set.
    // (The old `cfg!(android) && zero_copy_available()` compared the call with
    // itself on Android, so it could never fail.)
    let expected = if cfg!(target_os = "android") {
        let declared = std::env::var("IRON_EXPECT_ZERO_COPY")
            .map_err(|_| "on Android set IRON_EXPECT_ZERO_COPY to 1 or 0")?;
        declared == "1"
    } else {
        false
    };
    assert_eq!(iron_video::zero_copy_available(&gpu.device), expected);
    Ok(())
}

#[test]
fn a_frame_whose_pixel_count_overflows_is_refused_as_bad() -> Res<()> {
    let Some(gpu) = gpu()? else {
        return Ok(());
    };
    let Some(mut frames) = frames(&gpu)? else {
        return Ok(());
    };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    // 65536 × 65536 pixels do not fit in a u32: a bad frame, not a wrapped size.
    assert_eq!(
        frames
            .convert_nv12(&mut encoder, &Nv12::new(65536, 65536, &[], &[]))
            .err(),
        Some(VideoError::BadFrame)
    );
    Ok(())
}
