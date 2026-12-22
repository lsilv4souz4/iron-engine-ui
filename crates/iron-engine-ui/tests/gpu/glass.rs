//! Glass optics of the backdrop material: lens, edge light, luminance adaptation, dimming and interaction glow,
//! read back as pixels.

use crate::support::gpu::block_on;
use crate::support::gpu::gpu_lock;
use iron_engine_ui::render::{
    GlassOptics, GpuPrimitiveInstance, MaterialComposer, MaterialStyle, PrimitiveRenderer,
    RenderFrameParams,
};

type R = Result<(), Box<dyn std::error::Error>>;
const SIZE: u32 = 64;
const RECT: [f32; 4] = [8.0, 8.0, 48.0, 48.0];

/// Paints `backdrop`, applies one material over `RECT` and reads the pixels.
fn render(
    backdrop: &[GpuPrimitiveInstance],
    style: MaterialStyle,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    render_at(backdrop, style, 1.0)
}

/// Like [`render`] with the dp-to-pixel `scale` of the style lengths (`RECT`
/// is already in pixels, as the composer takes it).
fn render_at(
    backdrop: &[GpuPrimitiveInstance],
    style: MaterialStyle,
    scale: f32,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut composer = MaterialComposer::new(&device, format, [SIZE, SIZE], 1_048_576)?;
    let mut renderer = PrimitiveRenderer::new(&device, format);
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(RenderFrameParams {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        view: composer.scene_view(),
        width: SIZE,
        height: SIZE,
        scale_factor: 1.0,
        clear_color: wgpu::Color::BLACK,
        clear: true,
        instances: backdrop,
    });
    composer.apply(&device, &mut encoder, RECT, scale, style)?;
    queue.submit([encoder.finish()]);
    super::damage::pixels(&device, &queue, composer.scene_texture())
}

fn fill(value: f32) -> Vec<GpuPrimitiveInstance> {
    vec![GpuPrimitiveInstance {
        bounds: [0.0, 0.0, SIZE as f32, SIZE as f32],
        bg_color: [value, value, value, 1.0],
        ..Default::default()
    }]
}

fn stripes() -> Vec<GpuPrimitiveInstance> {
    (0..16)
        .map(|column| GpuPrimitiveInstance {
            bounds: [column as f32 * 4.0, 0.0, 2.0, SIZE as f32],
            bg_color: [1.0; 4],
            ..Default::default()
        })
        .collect()
}

/// Sharp, untinted material: the backdrop shows as is, so each optic is
/// measured alone.
fn clear_style(glass: GlassOptics) -> MaterialStyle {
    MaterialStyle {
        radius: 0.0,
        corner_radius: 12.0,
        tint: [0.0; 4],
        glass,
        ..Default::default()
    }
}

fn red(image: &[u8], x: usize, y: usize) -> u8 {
    image.get((y * SIZE as usize + x) * 4).copied().unwrap_or(0)
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn inactive_optics_change_no_pixel() -> R {
    let _gpu = gpu_lock();
    let plain = render(&stripes(), clear_style(GlassOptics::default()))?;
    // Directions and ranges alone, with every strength at zero, do nothing.
    let idle = render(
        &stripes(),
        clear_style(GlassOptics {
            light_angle: 90.0,
            luminance_range: [0.2, 0.8],
            glow_center: [10.0, 10.0],
            ..GlassOptics::default()
        }),
    )?;
    assert_eq!(plain, idle);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn edge_light_brightens_the_rim_facing_the_light() -> R {
    let _gpu = gpu_lock();
    let image = render(
        &fill(0.5),
        clear_style(GlassOptics {
            specular: 1.0,
            ..GlassOptics::default()
        }),
    )?;
    // Light from the top left (225 degrees): the top rim shines more.
    let top = red(&image, 32, 8);
    let bottom = red(&image, 32, 55);
    let centre = red(&image, 32, 32);
    assert!(top > bottom + 20, "topo {top}, base {bottom}");
    assert!(
        bottom > centre,
        "weak reflection on the opposite edge: {bottom} > {centre}"
    );
    let plain = render(&fill(0.5), clear_style(GlassOptics::default()))?;
    assert_eq!(centre, red(&plain, 32, 32), "the center does not change");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_lens_bends_the_backdrop_near_the_edge_only() -> R {
    let _gpu = gpu_lock();
    let flat = render(&stripes(), clear_style(GlassOptics::default()))?;
    let lens = render(
        &stripes(),
        clear_style(GlassOptics {
            lens: 6.0,
            ..GlassOptics::default()
        }),
    )?;
    let row = |image: &[u8], y: usize| (9..20).map(|x| red(image, x, y)).collect::<Vec<_>>();
    assert_ne!(
        row(&flat, 32),
        row(&lens, 32),
        "a borda esquerda curva o fundo"
    );
    // 24 dp inside, beyond the 12 dp band: unchanged.
    assert_eq!(red(&flat, 32, 32), red(&lens, 32, 32));
    assert_eq!(red(&flat, 33, 32), red(&lens, 33, 32));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn adaptation_keeps_the_backdrop_luminance_in_range() -> R {
    let _gpu = gpu_lock();
    let glass = GlassOptics {
        adaptive: 1.0,
        luminance_range: [0.2, 0.6],
        ..GlassOptics::default()
    };
    let white = red(&render(&fill(1.0), clear_style(glass))?, 32, 32);
    let black = red(&render(&fill(0.0), clear_style(glass))?, 32, 32);
    let mid = red(&render(&fill(0.4), clear_style(glass))?, 32, 32);
    assert!(
        (150..=156).contains(&white),
        "branco limitado a 0,6: {white}"
    );
    assert!((49..=53).contains(&black), "preto elevado a 0,2: {black}");
    assert!(
        (100..=104).contains(&mid),
        "inside the range nothing changes: {mid}"
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn dimming_darkens_the_backdrop() -> R {
    let _gpu = gpu_lock();
    let image = render(
        &fill(0.8),
        clear_style(GlassOptics {
            dim: 0.5,
            ..GlassOptics::default()
        }),
    )?;
    let centre = red(&image, 32, 32);
    assert!((100..=104).contains(&centre), "0,8 vezes 0,5: {centre}");
    // Outside the material nothing changes.
    assert_eq!(red(&image, 2, 2), 204);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_interaction_glow_is_brightest_at_its_centre() -> R {
    let _gpu = gpu_lock();
    let image = render(
        &fill(0.5),
        clear_style(GlassOptics {
            glow: 1.0,
            glow_center: [12.0, 12.0],
            ..GlassOptics::default()
        }),
    )?;
    let at = red(&image, 20, 20);
    let far = red(&image, 48, 48);
    assert!(at > far + 10, "centro {at}, longe {far}");
    assert!(at > 128, "o brilho clareia: {at}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn reduced_transparency_turns_the_glass_off() -> R {
    let _gpu = gpu_lock();
    let image = render(
        &stripes(),
        MaterialStyle {
            reduced_transparency: true,
            fallback: [0.0, 0.0, 1.0],
            corner_radius: 0.0,
            glass: GlassOptics {
                specular: 1.0,
                lens: 8.0,
                glow: 1.0,
                ..GlassOptics::default()
            },
            ..Default::default()
        },
    )?;
    for (x, y) in [(8, 8), (32, 32), (55, 55)] {
        let at = (y * SIZE as usize + x) * 4;
        assert_eq!(
            image.get(at..at + 4),
            Some(&[0u8, 0, 255, 255][..]),
            "({x}, {y})"
        );
    }
    Ok(())
}

#[test]
fn out_of_range_optics_are_rejected() {
    for glass in [
        GlassOptics {
            lens: 50.0,
            ..GlassOptics::default()
        },
        GlassOptics {
            specular: f32::NAN,
            ..GlassOptics::default()
        },
        GlassOptics {
            luminance_range: [0.8, 0.2],
            ..GlassOptics::default()
        },
    ] {
        assert!(!MaterialStyle {
            glass,
            ..Default::default()
        }
        .valid());
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn glass_lengths_follow_the_scale_like_the_corner_radius() -> R {
    let _gpu = gpu_lock();
    let glass = GlassOptics {
        glow: 1.0,
        glow_center: [8.0, 8.0],
        ..GlassOptics::default()
    };
    // 8 dp from the corner: 8 px at 1x, 16 px at 2x (RECT starts at 8 px).
    let one = render_at(&fill(0.3), clear_style(glass), 1.0)?;
    let two = render_at(&fill(0.3), clear_style(glass), 2.0)?;
    assert!(red(&one, 16, 16) > red(&one, 24, 24), "1x: center at 16 px");
    assert!(red(&two, 24, 24) > red(&two, 16, 16), "2x: center at 24 px");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn regular_glass_keeps_text_contrast_over_white_and_black_pixels() -> R {
    use iron_engine_ui::prelude::{GlassVariant, ThemeManager};
    use iron_engine_ui::render::GLASS_TEXT_CONTRAST;
    use md3_design::color::{Argb, ContrastLevel};
    let _gpu = gpu_lock();
    for dark in [false, true] {
        let theme = ThemeManager::new(Argb::from_rgb(103, 80, 164), dark, ContrastLevel::Standard);
        let text = theme.scheme().on_surface.to_linear_f32_rgba();
        let text_y = 0.2126 * text[0] + 0.7152 * text[1] + 0.0722 * text[2];
        for backdrop in [0.0, 1.0] {
            let image = render(
                &fill(backdrop),
                MaterialStyle::glass(GlassVariant::Regular, &theme),
            )?;
            let at = (32 * SIZE as usize + 32) * 4;
            let px = image.get(at..at + 3).ok_or("pixel")?;
            let y =
                (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
                    / 255.0;
            let ratio = (y.max(text_y) + 0.05) / (y.min(text_y) + 0.05);
            assert!(
                ratio >= GLASS_TEXT_CONTRAST - 0.15,
                "escuro={dark} fundo={backdrop}: contraste {ratio:.2}"
            );
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_own_border_is_a_thin_line_inside_the_shape_and_takes_the_glow() -> R {
    let _gpu = gpu_lock();
    let bordered = |glow: f32| MaterialStyle {
        border_width: 1.0,
        border_color: [1.0, 0.0, 0.0, 1.0],
        glass: GlassOptics {
            glow,
            glow_center: [24.0, 0.0],
            ..GlassOptics::default()
        },
        ..clear_style(GlassOptics::default())
    };
    let plain = render(&fill(0.2), clear_style(GlassOptics::default()))?;
    let line = render(&fill(0.2), bordered(0.0))?;
    // Top edge of RECT is y = 8: the first row is the line, the next is not.
    assert!(red(&line, 32, 8) > 200 && red(&plain, 32, 8) < 80, "line");
    assert_eq!(red(&line, 32, 10), red(&plain, 32, 10), "only the rim");
    assert_eq!(red(&line, 4, 32), red(&plain, 4, 32), "nothing outside");
    // The pointer light reaches the line.
    let lit = render(&fill(0.2), bordered(1.0))?;
    let green = |image: &[u8]| image[(8 * SIZE as usize + 32) * 4 + 1];
    assert!(
        green(&lit) > green(&line),
        "{} > {}",
        green(&lit),
        green(&line)
    );
    Ok(())
}

#[allow(clippy::indexing_slicing)] // An index out of the picture fails the test.
fn pixel(image: &[u8], x: u32, y: u32) -> [i32; 3] {
    let at = ((y * SIZE + x) * 4) as usize;
    [0, 1, 2].map(|c| i32::from(image[at + c]))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn compression_keeps_the_detail_of_a_backdrop_outside_the_range() -> R {
    let _guard = gpu_lock();
    let through = |value: f32, compress: f32| -> Result<i32, Box<dyn std::error::Error>> {
        let glass = GlassOptics {
            adaptive: 1.0,
            luminance_range: [0.6, 1.0],
            compress,
            ..Default::default()
        };
        let style = MaterialStyle {
            radius: 0.0,
            tint: [0.0; 4],
            saturation: 1.0,
            glass,
            ..Default::default()
        };
        Ok(pixel(&render(&fill(value), style)?, 32, 32)[0])
    };
    // Two dark tones: limited, they become one; compressed, they stay two.
    assert!((through(0.05, 0.0)? - through(0.4, 0.0)?).abs() <= 2);
    let (low, high) = (through(0.05, 1.0)?, through(0.4, 1.0)?);
    assert!(low >= 150 && high > low + 20, "{low} {high}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn the_shadow_falls_outside_the_shape_and_only_there() -> R {
    use iron_engine_ui::render::GlassShadow;
    let _guard = gpu_lock();
    let style = |opacity: f32| MaterialStyle {
        radius: 0.0,
        corner_radius: 12.0,
        tint: [0.0; 4],
        saturation: 1.0,
        glass: GlassOptics {
            shadow: GlassShadow {
                opacity,
                radius: 4.0,
                offset_y: 2.0,
                color: 0.0,
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let plain = render(&fill(1.0), style(0.0))?;
    let shaded = render(&fill(1.0), style(0.8))?;
    assert!(
        pixel(&shaded, 32, 58)[0] < pixel(&plain, 32, 58)[0] - 40,
        "under the glass"
    );
    assert_eq!(pixel(&shaded, 32, 32), pixel(&plain, 32, 32), "not inside");
    assert_eq!(
        pixel(&shaded, 1, 1),
        pixel(&plain, 1, 1),
        "ends at its reach"
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn dispersion_parts_the_colors_in_the_rim_only() -> R {
    let _guard = gpu_lock();
    let style = |dispersion: f32| MaterialStyle {
        radius: 0.0,
        corner_radius: 0.0,
        tint: [0.0; 4],
        saturation: 1.0,
        glass: GlassOptics {
            lens: 10.0,
            lens_width: 12.0,
            dispersion,
            ..Default::default()
        },
        ..Default::default()
    };
    let spread = |image: &[u8], x: std::ops::Range<u32>| {
        x.map(|x| {
            let [r, _, b] = pixel(image, x, 32);
            (r - b).abs()
        })
        .max()
        .unwrap_or(0)
    };
    let parted = render(&stripes(), style(0.5))?;
    assert!(spread(&parted, 9..18) > 25, "colors in the rim");
    assert!(spread(&parted, 24..40) <= 2, "none in the body");
    assert!(spread(&render(&stripes(), style(0.0))?, 9..40) <= 2);
    Ok(())
}
