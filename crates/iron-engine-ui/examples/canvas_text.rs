//! Text on the canvas (headless): alignment and baseline, outline, measurements,
//! text on a path, sub-pixel positions and LCD text over a white background.
//!
//! Draws on a 640x560 dp canvas at 2 px per dp and writes a PNG to
//! `std::env::temp_dir()`. The font is the embedded Roboto, for a
//! deterministic result.
//!
//! ```text
//! cargo run -p iron-engine-ui --example canvas_text
//! ```
//!
//! Gallery page to be added later (gallery folder being refactored).

use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use iron_engine_ui::image::encode_png_rgba;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, CanvasText, LcdOrder, Path2D, StrokeStyle, TextAlign, TextBaseline,
};
use iron_engine_ui::text::GlyphAtlas;

const W: f32 = 640.0;
const H: f32 = 560.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
    LayoutRect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Saves the canvas as PNG (compositing over white) in `temp_dir`.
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
    let mut atlas = GlyphAtlas::new(2048);
    atlas.set_primary_font(
        Arc::from(include_bytes!("../../md3-fonts/assets/roboto/Roboto-Variable.ttf") as &[u8]),
        0,
    )?;
    let mut ctx = CanvasText::new();
    let mut c = Canvas2D::new(W, H, 2.0);
    c.clear(CanvasColor::rgba(255, 255, 255, 255));

    // 1) Alignment (columns) x baseline (rows), with a guide at the anchor point.
    c.state_mut().font.size = 16.0;
    c.set_fill(CanvasColor::rgba(20, 20, 20, 255));
    let aligns = [TextAlign::Start, TextAlign::Center, TextAlign::End];
    let baselines = [
        TextBaseline::Alphabetic,
        TextBaseline::Top,
        TextBaseline::Middle,
        TextBaseline::Bottom,
    ];
    for (col, align) in aligns.iter().enumerate() {
        for (row, baseline) in baselines.iter().enumerate() {
            let ax = 120.0 + col as f32 * 160.0;
            let ay = 60.0 + row as f32 * 36.0;
            c.set_stroke(CanvasColor::rgba(230, 120, 120, 255));
            c.set_stroke_style(StrokeStyle::new(1.0));
            let mut guide = Path2D::new();
            guide.move_to(ax, ay - 14.0);
            guide.line_to(ax, ay + 14.0);
            c.stroke(&guide);
            c.state_mut().text_align = *align;
            c.state_mut().text_baseline = *baseline;
            c.fill_text(&mut ctx, &mut atlas, "Hamburgefonts", ax, ay);
        }
    }
    c.state_mut().text_align = TextAlign::Start;
    c.state_mut().text_baseline = TextBaseline::Alphabetic;

    // 2) Outline (stroke_text) and fill with a different color.
    c.state_mut().font.size = 28.0;
    c.set_stroke(CanvasColor::rgba(30, 60, 180, 255));
    c.set_stroke_style(StrokeStyle::new(1.2));
    c.stroke_text(&mut ctx, &mut atlas, "Contorno", 20.0, 240.0);
    c.set_fill(CanvasColor::rgba(120, 170, 240, 255));
    c.fill_text(&mut ctx, &mut atlas, "Preenchido", 20.0, 280.0);

    // 3) Measurements: text box from measure_text.
    let sample = "Text measurement";
    c.state_mut().font.size = 20.0;
    let metrics = c.measure_text(&mut atlas, sample);
    c.set_fill(CanvasColor::rgba(40, 40, 40, 255));
    c.fill_text(&mut ctx, &mut atlas, sample, 20.0, 330.0);
    c.set_stroke(CanvasColor::rgba(60, 170, 90, 255));
    c.set_stroke_style(StrokeStyle::new(1.0));
    let mut boxed = Path2D::new();
    boxed.rect(rect(
        20.0,
        330.0 - metrics.ascent,
        metrics.width,
        metrics.ascent + metrics.descent,
    ));
    c.stroke(&boxed);
    c.state_mut().font.size = 16.0;
    c.set_fill(CanvasColor::rgba(40, 40, 40, 255));
    let label = format!("largura {:.1} dp", metrics.width);
    c.fill_text(&mut ctx, &mut atlas, &label, 20.0, 362.0);

    // 4) Text on a curved path (ellipse arc).
    let mut arc = Path2D::new();
    arc.ellipse(
        480.0,
        300.0,
        130.0,
        110.0,
        0.0,
        std::f32::consts::PI * 1.15,
        std::f32::consts::PI * 1.85,
        false,
    );
    c.set_stroke(CanvasColor::rgba(220, 220, 230, 255));
    c.set_stroke_style(StrokeStyle::new(1.0));
    c.stroke(&arc);
    c.state_mut().font.size = 18.0;
    c.set_fill(CanvasColor::rgba(150, 40, 130, 255));
    c.fill_text_on_path(&mut ctx, &mut atlas, "Texto em caminho curvo", &arc, 0.0);

    // 5) Sub-pixel positions: the same word at x+0, +0.25, +0.5, +0.75.
    c.state_mut().font.size = 22.0;
    c.set_fill(CanvasColor::rgba(20, 20, 20, 255));
    for (row, frac) in [0.0f32, 0.25, 0.5, 0.75].into_iter().enumerate() {
        let y = 420.0 + row as f32 * 30.0;
        c.fill_text(&mut ctx, &mut atlas, "Iron Engine", 20.0 + frac, y);
    }

    // 6) LCD text (RGB subpixel) on an opaque white background, no effects.
    c.state_mut().font.size = 22.0;
    c.state_mut().lcd = Some(LcdOrder::Rgb);
    c.set_fill(CanvasColor::rgba(20, 20, 20, 255));
    c.fill_text(&mut ctx, &mut atlas, "LCD RGB: sharp text", 300.0, 440.0);
    c.state_mut().lcd = None;
    c.fill_text(&mut ctx, &mut atlas, "Gray: same text", 300.0, 480.0);

    let path = save_png(&c, "canvas_text.png")?;
    println!("PNG: {}", path.display());
    Ok(())
}
