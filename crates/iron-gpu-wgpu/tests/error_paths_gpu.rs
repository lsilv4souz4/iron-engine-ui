//! The named errors of the readback and the ordered renderer, raised on a
//! real device. With no adapter available, the tests pass without doing
//! anything (as in `video_yuv_gpu.rs`).
#![cfg(not(target_arch = "wasm32"))]

use iron_gpu_wgpu::{
    read_texture_rgba, GpuMemoryTracker, IntermediatePrecision, OrderedRenderer, RenderError,
    TextureReadbackError,
};

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        iron_engine_runtime::conductor::block_on(instance.request_adapter(&Default::default()))
            .ok()?;
    iron_engine_runtime::conductor::block_on(adapter.request_device(&Default::default())).ok()
}

fn texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Rectangles that are empty or reach past an edge (one of them by
/// overflowing `x + w`) are refused with the rectangle and the texture size,
/// before any GPU work; a rectangle touching the far corner still reads.
#[test]
fn reading_outside_the_texture_names_the_rect_and_the_size() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let texture = texture(&device, 8, 4);
    for rect in [
        [0, 0, 9, 1],
        [7, 0, 2, 1],
        [0, 4, 1, 1],
        [0, 2, 1, 3],
        [0, 0, 0, 1],
        [0, 0, 1, 0],
        [u32::MAX, 0, 2, 1],
        [0, u32::MAX, 1, 2],
    ] {
        let err = read_texture_rgba(&device, &queue, &texture, rect, false).err();
        assert!(
            matches!(
                err,
                Some(TextureReadbackError::RectOutsideTexture { rect: r, width: 8, height: 4 })
                    if r == rect
            ),
            "{rect:?} -> {err:?}"
        );
        assert_eq!(
            err.map(|e| e.to_string()),
            Some(format!(
                "readback rect outside the texture ({rect:?} in 8x4)"
            ))
        );
    }
    let image = read_texture_rgba(&device, &queue, &texture, [6, 3, 2, 1], false);
    assert!(
        matches!(&image, Ok(image) if (image.width, image.height) == (2, 1)),
        "{image:?}"
    );
}

/// An 8-bit renderer asked to grow past its budget keeps its size and says
/// so with `ResizeOverBudget`.
#[test]
fn an_eight_bit_resize_over_the_budget_is_refused() -> Result<(), RenderError> {
    let Some((device, _queue)) = gpu() else {
        return Ok(());
    };
    // 64x64 RGBA8 fits twice; six half-float scenes do not, so 8-bit.
    let budget = 64 * 64 * 4 * 2;
    let mut renderer = OrderedRenderer::new(
        &device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [64, 64],
        budget,
    )?;
    assert_ne!(
        renderer.intermediate_format(),
        Some(wgpu::TextureFormat::Rgba16Float)
    );
    let err = renderer.resize(&device, [128, 128]).err();
    assert!(
        matches!(
            err,
            Some(RenderError::ResizeOverBudget { size: [128, 128], budget_bytes })
                if budget_bytes == budget
        ),
        "{err:?}"
    );
    assert_eq!(
        err.map(|e| e.to_string()),
        Some(format!(
            "Material resize exceeds size/budget (128x128 in {budget} bytes)"
        ))
    );
    assert_eq!(renderer.viewport_size(), [64, 64], "size kept");
    renderer.resize(&device, [64, 32])?;
    assert_eq!(
        renderer.viewport_size(),
        [64, 32],
        "still resizes within budget"
    );
    Ok(())
}

/// A half-float renderer (where the device has half-float) that grows past
/// its budget goes through the 8-bit rebuild; the refusal is still the
/// resize's own error, not the creation one, and the renderer is kept.
#[test]
fn a_half_float_resize_over_the_budget_is_refused_as_a_resize() -> Result<(), RenderError> {
    let Some((device, _queue)) = gpu() else {
        return Ok(());
    };
    let budget = 1 << 20;
    let mut renderer = OrderedRenderer::new(
        &device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        [64, 64],
        budget,
    )?;
    let before = renderer.intermediate_format();
    let err = renderer.resize(&device, [1024, 1024]).err();
    assert!(
        matches!(
            err,
            Some(RenderError::ResizeOverBudget { size: [1024, 1024], budget_bytes })
                if budget_bytes == budget
        ),
        "intermediate {before:?}: {err:?}"
    );
    assert_eq!(renderer.viewport_size(), [64, 64]);
    assert_eq!(renderer.intermediate_format(), before, "renderer kept");
    Ok(())
}

/// A size past the device's texture limit is refused as a resize at every
/// precision (with `High` the budget would follow the size, so only the
/// limit stops it); a zero dimension is `InvalidViewportSize`.
#[test]
fn a_resize_past_the_device_limit_is_refused() -> Result<(), RenderError> {
    let Some((device, _queue)) = gpu() else {
        return Ok(());
    };
    let too_wide = [device.limits().max_texture_dimension_2d + 1, 64];
    for precision in [IntermediatePrecision::Compact, IntermediatePrecision::High] {
        let mut renderer = OrderedRenderer::new_with_precision(
            &device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [64, 64],
            1 << 20,
            GpuMemoryTracker::default(),
            precision,
        )?;
        let err = renderer.resize(&device, too_wide).err();
        assert!(
            matches!(err, Some(RenderError::ResizeOverBudget { size, .. }) if size == too_wide),
            "{precision:?}: {err:?}"
        );
        assert_eq!(renderer.viewport_size(), [64, 64]);
        let err = renderer.resize(&device, [0, 4]).err();
        assert!(
            matches!(err, Some(RenderError::InvalidViewportSize { size: [0, 4] })),
            "{err:?}"
        );
    }
    Ok(())
}
