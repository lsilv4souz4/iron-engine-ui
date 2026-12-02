//! Canvas measurements (headless) as a markdown table: filling 1000
//! paths, shadow, blur, blend modes, text with cold and warm cache,
//! `draw_bitmap` with filters and mipmaps, and layers.
//!
//! Each measurement is the best of 5 runs (`std::time::Instant`), in ms.
//! Only meaningful in release:
//!
//! ```text
//! cargo run --release -p iron-engine-ui --example canvas_bench
//! ```
//!
//! Gallery page to be added later (gallery folder being refactored).

use std::cmp::Ordering;
use std::error::Error;
use std::sync::Arc;
use std::time::Instant;

use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::render::{
    Bitmap, BlendMode, Canvas2D, CanvasColor, CanvasFilter, CanvasText, ImageFilter, Path2D, Shadow,
};
use iron_engine_ui::text::GlyphAtlas;

const W: f32 = 1024.0;
const H: f32 = 768.0;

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

/// Best time, in ms, of 5 runs of `f`.
fn best_ms<F: FnMut()>(mut f: F) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let t = Instant::now();
        f();
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    best
}

/// Opaque RGBA pixels of a `size` x `size` checkerboard with squares of `cell` px.
fn checker_px(size: u32, cell: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let on = (x / cell + y / cell).is_multiple_of(2);
            px.extend_from_slice(if on {
                &[255, 255, 255, 255]
            } else {
                &[20, 60, 120, 255]
            });
        }
    }
    px
}

/// Draws 100 lines of `line` (one `fill_text` per line).
fn draw_lines(c: &mut Canvas2D, ctx: &mut CanvasText, atlas: &mut GlyphAtlas, line: &str) {
    for i in 0..100 {
        c.fill_text(ctx, atlas, line, 10.0, 10.0 + i as f32 * 7.0);
    }
}

fn row(table: &mut Vec<(String, String)>, label: &str, value: String) {
    table.push((label.to_string(), value));
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let full = rect_path(0.0, 0.0, W, H);

    // 1) Fill of 1000 small paths (paths already built).
    let paths: Vec<Path2D> = (0..1000)
        .map(|i| rect_path((i % 40) as f32 * 25.0, (i / 40) as f32 * 25.0, 20.0, 20.0))
        .collect();
    let mut c = Canvas2D::new(W, H, 1.0);
    c.set_fill(CanvasColor::rgba(60, 120, 200, 255));
    let t = best_ms(|| {
        for p in &paths {
            c.fill(p);
        }
    });
    row(&mut rows, "fill de 1000 caminhos", format!("{t:.3}"));

    // 2) Shadow with a 4 dp blur on a 200x200 rectangle.
    let sq = rect_path(300.0, 200.0, 200.0, 200.0);
    c.set_shadow(Some(Shadow::new(
        CanvasColor::rgba(0, 0, 0, 160),
        0.0,
        0.0,
        4.0,
    )));
    let t = best_ms(|| c.fill(&sq));
    c.set_shadow(None);
    row(
        &mut rows,
        "shadow (blur 4 dp), 200x200 rectangle on 1024x768",
        format!("{t:.3}"),
    );

    // 3) Gaussian blur filter over the whole area, sigma 2/8/32.
    for sigma in [2.0f32, 8.0, 32.0] {
        c.set_filters(vec![CanvasFilter::Blur(sigma)]);
        let t = best_ms(|| c.fill(&rect_path(150.0, 120.0, 720.0, 520.0)));
        row(
            &mut rows,
            &format!("filtro blur sigma {sigma} em 1024x768"),
            format!("{t:.3}"),
        );
    }
    c.set_filters(Vec::new());

    // 4) Compositing a 1024x768 layer for each of the 24 blend modes.
    let mut per_mode: Vec<(&'static str, f64)> = Vec::new();
    for mode in BlendMode::ALL {
        let t = best_ms(|| {
            c.save_layer(1.0, mode, Vec::new());
            c.fill(&full);
            c.restore();
        });
        per_mode.push((mode.name(), t));
    }
    let cmp = |a: &&(&str, f64), b: &&(&str, f64)| a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal);
    let min = per_mode.iter().min_by(cmp).copied().unwrap_or(("-", 0.0));
    let max = per_mode.iter().max_by(cmp).copied().unwrap_or(("-", 0.0));
    row(
        &mut rows,
        "24 blend modes, 1024x768 layer (min / max)",
        format!(
            "min {:.3} ({}) / max {:.3} ({})",
            min.1, min.0, max.1, max.0
        ),
    );

    // 5) Text: 100 lines of 100 glyphs = 10 000 glyphs via fill_text.
    let mut atlas = GlyphAtlas::new(2048);
    atlas.set_primary_font(
        Arc::from(include_bytes!("../../md3-fonts/assets/roboto/Roboto-Variable.ttf") as &[u8]),
        0,
    )?;
    let line: String =
        "Iron Engine 0123456789 abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ "
            .chars()
            .cycle()
            .take(100)
            .collect();
    c.set_fill(CanvasColor::rgba(20, 20, 20, 255));
    c.state_mut().font.size = 12.0;

    let mut cold_stats = (0u64, 0u64, 0usize);
    let t_cold = best_ms(|| {
        let mut ctx = CanvasText::new();
        draw_lines(&mut c, &mut ctx, &mut atlas, &line);
        cold_stats = ctx.cache_stats();
    });
    row(
        &mut rows,
        "10 000 glifos, fill_text, cache frio",
        format!("{t_cold:.3}"),
    );
    row(
        &mut rows,
        "  cache frio: (acertos, faltas, entradas)",
        format!("{:?}", cold_stats),
    );

    let mut ctx = CanvasText::new();
    draw_lines(&mut c, &mut ctx, &mut atlas, &line);
    let t_warm = best_ms(|| draw_lines(&mut c, &mut ctx, &mut atlas, &line));
    row(
        &mut rows,
        "10 000 glifos, fill_text, cache quente",
        format!("{t_warm:.3}"),
    );
    row(
        &mut rows,
        "  cache quente: (acertos, faltas, entradas)",
        format!("{:?}", ctx.cache_stats()),
    );

    // 6) draw_bitmap 1024x1024 -> 256x256 (mipmaps on/off) e 256 -> 1024.
    let big_px = checker_px(1024, 8);
    let plain = Bitmap::from_premultiplied(1024, 1024, big_px.clone()).ok_or("invalid bitmap")?;
    let mipped = Bitmap::from_premultiplied(1024, 1024, big_px)
        .ok_or("invalid bitmap")?
        .with_mipmaps();
    let small = Bitmap::from_premultiplied(256, 256, checker_px(256, 2)).ok_or("invalid bitmap")?;
    let mut bc = Canvas2D::new(1024.0, 1024.0, 1.0);
    let filters = [
        (ImageFilter::Nearest, "Nearest"),
        (ImageFilter::Bilinear, "Bilinear"),
        (ImageFilter::Bicubic, "Bicubic"),
    ];
    for (filter, name) in filters {
        bc.set_image_filter(filter);
        for (bm, mip) in [(&plain, "without mipmaps"), (&mipped, "with mipmaps")] {
            let t = best_ms(|| {
                bc.draw_bitmap(
                    bm,
                    rect(0.0, 0.0, 1024.0, 1024.0),
                    rect(0.0, 0.0, 256.0, 256.0),
                );
            });
            row(
                &mut rows,
                &format!("draw_bitmap 1024->256, {name}, {mip}"),
                format!("{t:.3}"),
            );
        }
    }
    for (filter, name) in filters {
        bc.set_image_filter(filter);
        let t = best_ms(|| {
            bc.draw_bitmap(
                &small,
                rect(0.0, 0.0, 256.0, 256.0),
                rect(0.0, 0.0, 1024.0, 1024.0),
            );
        });
        row(
            &mut rows,
            &format!("draw_bitmap 256->1024, {name}"),
            format!("{t:.3}"),
        );
    }

    // 7) save_layer + restore with no drawing on 1024x768.
    let t = best_ms(|| {
        c.save_layer(1.0, BlendMode::SrcOver, Vec::new());
        c.restore();
    });
    row(
        &mut rows,
        "save_layer + restore em 1024x768",
        format!("{t:.3}"),
    );

    println!("| Caso | Melhor de 5 (ms) |");
    println!("|---|---:|");
    for (label, value) in &rows {
        println!("| {label} | {value} |");
    }
    Ok(())
}
