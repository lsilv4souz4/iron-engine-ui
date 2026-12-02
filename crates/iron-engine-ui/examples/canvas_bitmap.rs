//! Bitmap canvas (headless): sampling, mipmaps, 9-slice, patterns, alpha
//! mask and `ImageData` round trip.
//!
//! Draws on a 640x480 pixel canvas and writes a PNG to `std::env::temp_dir()`.
//!
//! ```text
//! cargo run -p iron-engine-ui --example canvas_bitmap
//! ```
//!
//! Gallery page to be added later (gallery folder being refactored).

use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use iron_engine_ui::image::encode_png_rgba;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    Bitmap, Canvas2D, CanvasColor, ImageData, ImageFilter, NineSlice, Path2D, Pattern,
};

const W: f32 = 640.0;
const H: f32 = 480.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
    LayoutRect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Checkerboard of `cells` squares per side, `texels` texels per square.
fn checker(texels: u32, cells: u32, a: [u8; 4], b: [u8; 4]) -> Result<Bitmap, Box<dyn Error>> {
    let size = texels * cells;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let on = ((x / texels) + (y / texels)).is_multiple_of(2);
            px.extend_from_slice(if on { &a } else { &b });
        }
    }
    Bitmap::from_premultiplied(size, size, px).ok_or_else(|| "invalid size".into())
}

/// RGBA gradient: red along x, green along y, constant blue.
fn gradient(size: u32) -> Result<Bitmap, Box<dyn Error>> {
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let span = (size - 1).max(1);
    for y in 0..size {
        for x in 0..size {
            let r = (x * 255 / span) as u8;
            let g = (y * 255 / span) as u8;
            data.extend_from_slice(&[r, g, 200, 255]);
        }
    }
    let img = ImageData::from_rgba(size, size, data).ok_or("invalid size")?;
    Ok(Bitmap::from_image_data(&img))
}

/// 24x24 button with a 6-texel blue border and a light center.
fn button_bitmap() -> Result<Bitmap, Box<dyn Error>> {
    let size = 24u32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let edge = x < 6 || y < 6 || x >= size - 6 || y >= size - 6;
            let px = if edge {
                [60, 80, 160, 255]
            } else {
                [220, 230, 255, 255]
            };
            data.extend_from_slice(&px);
        }
    }
    let img = ImageData::from_rgba(size, size, data).ok_or("invalid size")?;
    Ok(Bitmap::from_image_data(&img))
}

/// Converts the canvas to PNG (compositing over white) and writes it to `temp_dir`.
fn save_png(canvas: &Canvas2D, name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let (w, h) = canvas.size_px();
    let img = canvas.get_image_data(0, 0, w, h);
    let mut rgba = Vec::with_capacity(img.data.len());
    for &[r, g, b, a] in img.data.as_chunks::<4>().0 {
        let a = u32::from(a);
        let mix = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
        rgba.extend_from_slice(&[mix(r), mix(g), mix(b), 255]);
    }
    let png = encode_png_rgba(w, h, &rgba)?;
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, png)?;
    Ok(path)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut canvas = Canvas2D::new(W, H, 1.0);
    canvas.clear(CanvasColor::rgba(255, 255, 255, 255));

    // 1) Upscale 8x8 -> 128x128 with Nearest, Bilinear and Bicubic (side by side).
    let grad8 = gradient(8)?;
    for (i, filter) in [
        ImageFilter::Nearest,
        ImageFilter::Bilinear,
        ImageFilter::Bicubic,
    ]
    .into_iter()
    .enumerate()
    {
        let x = 20.0 + i as f32 * 150.0;
        canvas.set_image_filter(filter);
        canvas.draw_bitmap(
            &grad8,
            rect(0.0, 0.0, 8.0, 8.0),
            rect(x, 20.0, 128.0, 128.0),
        );
    }
    canvas.set_image_filter(ImageFilter::Bilinear);

    // 2) Downscale 512x512 -> 64x64: without mipmaps (jagged) and with mipmaps (smooth).
    let fine = checker(1, 512, [255, 255, 255, 255], [0, 0, 0, 255])?;
    let fine_mip = fine.clone().with_mipmaps();
    canvas.draw_bitmap(
        &fine,
        rect(0.0, 0.0, 512.0, 512.0),
        rect(20.0, 180.0, 64.0, 64.0),
    );
    canvas.draw_bitmap(
        &fine_mip,
        rect(0.0, 0.0, 512.0, 512.0),
        rect(110.0, 180.0, 64.0, 64.0),
    );

    // 3) Button 9-slice at 3 sizes.
    let button = button_bitmap()?;
    for (w, h, y) in [
        (120.0, 36.0, 270.0),
        (200.0, 50.0, 320.0),
        (280.0, 72.0, 380.0),
    ] {
        canvas.draw_nine_slice(&button, NineSlice::uniform(6.0), rect(20.0, y, w, h));
    }

    // 4) Fill with a repeated pattern in a rounded rectangle.
    let tiles = Arc::new(checker(8, 2, [255, 255, 255, 255], [90, 150, 90, 255])?);
    canvas.set_fill(Pattern::repeat(tiles));
    let mut round = Path2D::new();
    round.round_rect(rect(330.0, 180.0, 280.0, 120.0), 24.0);
    canvas.fill(&round);

    // 5) Alpha mask: horizontal transparency ramp over a solid rectangle.
    let mut ramp = Vec::with_capacity(64 * 4 * 4);
    for _ in 0..4 {
        for x in 0..64u32 {
            let a = (x * 255 / 63) as u8;
            ramp.extend_from_slice(&[0, 0, 0, a]);
        }
    }
    let mask_img = ImageData::from_rgba(64, 4, ramp).ok_or("invalid size")?;
    let mask = Arc::new(Bitmap::from_image_data(&mask_img));
    canvas.set_alpha_mask(Some((mask, rect(330.0, 330.0, 280.0, 60.0))));
    canvas.set_fill(CanvasColor::rgba(200, 40, 120, 255));
    let mut band = Path2D::new();
    band.rect(rect(330.0, 330.0, 280.0, 60.0));
    canvas.fill(&band);
    canvas.set_alpha_mask(None);

    // 6) Ida e volta put/get_image_data: gradiente 32x32 colocado e relido.
    let src = ImageData::from_rgba(32, 32, gradient_rgba(32)).ok_or("invalid size")?;
    canvas.put_image_data(&src, 330, 400);
    let back = canvas.get_image_data(330, 400, 32, 32);
    let same = back.data == src.data;
    println!(
        "put/get_image_data round trip: {}",
        if same { "identical" } else { "different" }
    );

    let path = save_png(&canvas, "canvas_bitmap.png")?;
    println!("PNG: {}", path.display());
    Ok(())
}

/// RGBA pixels (not premultiplied) of the gradient used in the round trip.
fn gradient_rgba(size: u32) -> Vec<u8> {
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let span = (size - 1).max(1);
    for y in 0..size {
        for x in 0..size {
            data.extend_from_slice(&[(x * 255 / span) as u8, (y * 255 / span) as u8, 90, 255]);
        }
    }
    data
}
