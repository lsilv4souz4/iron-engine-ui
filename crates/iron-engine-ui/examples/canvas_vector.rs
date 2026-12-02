//! Vector canvas (headless): state, transforms, fill rules,
//! gradients, ellipses and arcs, shadows, filters, blend modes, layers,
//! anti-aliased clipping and strokes aligned or not to the pixel grid.
//!
//! Draws on a 640x940 pixel canvas (the blend-mode grid takes up the
//! bottom part) and writes a PNG to `std::env::temp_dir()`.
//!
//! ```text
//! cargo run -p iron-engine-ui --example canvas_vector
//! ```
//!
//! Gallery page to be added later (gallery folder being refactored).

use std::error::Error;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::path::PathBuf;

use iron_engine_ui::image::encode_png_rgba;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    BlendMode, Canvas2D, CanvasColor, CanvasFilter, ColorMatrix, FillRule, GradientStop, Path2D,
    Shadow, StrokeStyle, VectorPaint,
};

const W: f32 = 640.0;
const H: f32 = 940.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
    LayoutRect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Path2D {
    let mut p = Path2D::new();
    p.rect(rect(x, y, w, h));
    p
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Path2D {
    let mut p = Path2D::new();
    p.ellipse(cx, cy, r, r, 0.0, 0.0, TAU, false);
    p
}

/// Five-pointed star (pentagram) as a single self-crossing outline.
fn pentagram(cx: f32, cy: f32, r: f32) -> Path2D {
    let mut p = Path2D::new();
    for i in 0..5 {
        let a = -FRAC_PI_2 + (i * 2 % 5) as f32 * TAU / 5.0;
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        if i == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    p.close();
    p
}

fn stop(offset: f32, r: u8, g: u8, b: u8) -> GradientStop {
    GradientStop::new(offset, CanvasColor::rgba(r, g, b, 255))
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
    let mut c = Canvas2D::new(W, H, 1.0);
    c.clear(CanvasColor::rgba(250, 250, 252, 255));

    // 1) save/restore with transforms: three rotated and scaled squares.
    for i in 0..3 {
        c.save();
        c.translate(60.0 + i as f32 * 60.0, 60.0);
        c.rotate(i as f32 * 0.35);
        c.scale_by(1.0 - i as f32 * 0.2, 1.0 - i as f32 * 0.2);
        c.set_fill(CanvasColor::rgba(40 + 80 * i as u8, 110, 200, 255));
        c.fill(&rect_path(-22.0, -22.0, 44.0, 44.0));
        c.restore();
    }

    // 2) Even-odd rule (left) x non-zero (right) on the same star.
    c.set_fill(CanvasColor::rgba(200, 90, 30, 255));
    c.set_fill_rule(FillRule::EvenOdd);
    c.fill(&pentagram(90.0, 200.0, 60.0));
    c.set_fill_rule(FillRule::NonZero);
    c.set_fill(CanvasColor::rgba(30, 140, 90, 255));
    c.fill(&pentagram(200.0, 200.0, 60.0));

    // 3) Linear, radial and conic gradients.
    let linear = VectorPaint::Linear {
        from: (270.0, 150.0),
        to: (370.0, 150.0),
        stops: vec![stop(0.0, 255, 80, 80), stop(1.0, 80, 80, 255)],
    };
    c.set_fill(linear);
    c.fill(&rect_path(270.0, 150.0, 100.0, 100.0));

    let radial = VectorPaint::Radial {
        center: (420.0, 200.0),
        radius: 50.0,
        stops: vec![stop(0.0, 255, 255, 180), stop(1.0, 200, 120, 20)],
    };
    c.set_fill(radial);
    c.fill(&circle_path(420.0, 200.0, 50.0));

    let conic = VectorPaint::Conic {
        center: (530.0, 200.0),
        angle: 0.0,
        stops: vec![
            stop(0.0, 255, 0, 0),
            stop(0.33, 0, 255, 0),
            stop(0.66, 0, 0, 255),
            stop(1.0, 255, 0, 0),
        ],
    };
    c.set_fill(conic);
    c.fill(&circle_path(530.0, 200.0, 50.0));

    // 4) Ellipse and SVG arc (arc_to_svg from the last point).
    c.set_fill(CanvasColor::rgba(120, 60, 160, 255));
    c.fill(&{
        let mut p = Path2D::new();
        p.ellipse(90.0, 320.0, 60.0, 28.0, PI / 8.0, 0.0, TAU, false);
        p
    });
    c.set_stroke(CanvasColor::rgba(20, 20, 20, 255));
    c.set_stroke_style(StrokeStyle::new(3.0));
    let mut arc = Path2D::new();
    arc.move_to(170.0, 340.0);
    arc.arc_to_svg(60.0, 40.0, 0.0, true, true, 260.0, 340.0);
    c.stroke(&arc);

    // 5) Shadow with a 4 dp blur, offset.
    c.set_shadow(Some(Shadow::new(
        CanvasColor::rgba(0, 0, 0, 150),
        6.0,
        8.0,
        4.0,
    )));
    c.set_fill(CanvasColor::rgba(255, 255, 255, 255));
    let mut card = Path2D::new();
    card.round_rect(rect(300.0, 300.0, 120.0, 70.0), 12.0);
    c.fill(&card);
    c.set_shadow(None);

    // 6) Filtros: desfoque gaussiano e matriz de cor (escala de cinza).
    c.set_fill(CanvasColor::rgba(220, 40, 40, 255));
    c.set_filters(vec![CanvasFilter::Blur(3.0)]);
    c.fill(&circle_path(470.0, 330.0, 30.0));
    c.set_filters(vec![CanvasFilter::Color(ColorMatrix::grayscale(1.0))]);
    c.fill(&rect_path(515.0, 300.0, 60.0, 60.0));
    c.set_filters(Vec::new());

    // 7) Os 24 modos de mistura em grade 6x4 (destino azul, fonte laranja).
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let (col, row) = ((i % 6) as f32, (i / 6) as f32);
        let x = 20.0 + col * 104.0;
        let cell_y = 500.0 + row * 110.0;
        c.set_blend_mode(BlendMode::SrcOver);
        c.set_fill(CanvasColor::rgba(40, 90, 220, 255));
        c.fill(&circle_path(x + 30.0, cell_y + 22.0, 20.0));
        c.set_blend_mode(mode);
        c.set_fill(CanvasColor::rgba(250, 150, 30, 255));
        c.fill(&rect_path(x + 20.0, cell_y + 8.0, 40.0, 30.0));
    }
    c.set_blend_mode(BlendMode::SrcOver);

    // 8) Layer with group opacity: two overlapping circles.
    c.save_layer(0.5, BlendMode::SrcOver, Vec::new());
    c.set_fill(CanvasColor::rgba(30, 30, 200, 255));
    c.fill(&circle_path(60.0, 420.0, 40.0));
    c.set_fill(CanvasColor::rgba(200, 30, 30, 255));
    c.fill(&circle_path(90.0, 420.0, 40.0));
    c.restore();

    // 9) Clip with antialiasing by circle: diagonal stripes inside it.
    c.save();
    c.clip(&circle_path(220.0, 420.0, 40.0));
    c.set_stroke(CanvasColor::rgba(20, 120, 60, 255));
    c.set_stroke_style(StrokeStyle::new(6.0));
    for k in 0..12 {
        let x = 180.0 + k as f32 * 10.0;
        let mut line = Path2D::new();
        line.move_to(x, 380.0);
        line.line_to(x + 40.0, 460.0);
        c.stroke(&line);
    }
    c.restore();

    // 10) 1 px strokes: pixel-aligned (left) x unaligned.
    c.set_stroke(CanvasColor::rgba(0, 0, 0, 255));
    c.set_stroke_style(StrokeStyle::new(1.0));
    for (snap, x0) in [(true, 320.0), (false, 400.0)] {
        c.set_pixel_snap(snap);
        for k in 0..6 {
            let x = x0 + k as f32 * 6.0 + k as f32 * 0.25;
            let mut line = Path2D::new();
            line.move_to(x, 400.0);
            line.line_to(x, 470.0);
            c.stroke(&line);
        }
    }
    c.set_pixel_snap(false);

    let path = save_png(&c, "canvas_vector.png")?;
    println!("PNG: {}", path.display());
    Ok(())
}
