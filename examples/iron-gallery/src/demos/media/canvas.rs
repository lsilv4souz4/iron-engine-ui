//! Canvas page: the `Canvas2D` (vector, effects, bitmap and text) drawn in
//! four sections. Only composes public APIs.
//!
//! Each section draws on a `Canvas2D` at the window scale of the current
//! frame, so the raster is sharp on HiDPI screens. The CPU raster runs on the
//! compute executor (`Md3Deferred::background`): the page opens with the
//! height of each section reserved and the textures come in one per frame.
//! The result is shown as an RGBA image of physical pixels filling the
//! logical box. The page has no animation: once mounted, it rests.

use std::sync::Arc;

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use iron_engine_ui::core::dirty::Retained;
use iron_engine_ui::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::frame_scale_factor;
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::ThemeManager;
use iron_engine_ui::render::GpuPrimitiveInstance;
use iron_engine_ui::render::TextureHandle;
use iron_engine_ui::render::{
    Bitmap, BlendMode, Canvas2D, CanvasColor, CanvasFilter, CanvasText, ColorMatrix, FillRule,
    GradientStop, ImageData, ImageFilter, LcdOrder, LineCap, LineJoin, NineSlice, Path2D, Pattern,
    Shadow, StrokeStyle, TextAlign, TextBaseline, VectorPaint,
};
use iron_engine_ui::text::GlyphAtlas;
use iron_engine_ui::widgets::{Fit, ImageSource, Md3Deferred, Md3Image};

/// Logical width of the sections (fits in 360 dp with the page margin).
const W: f32 = 328.0;
const VECTOR_H: f32 = 440.0;
const EFFECTS_H: f32 = 380.0;
const BITMAP_H: f32 = 230.0;
const TEXT_H: f32 = 300.0;

pub const PAGE: Page = Page::new(
    "canvas",
    build_canvas_demo,
    GallerySection::Components,
    "Charts and drawing",
    "Canvas",
    "Canvas2D with vector, effects, bitmap and text, plus gradients, blending, 9-slice and path text.",
    "let mut c = Canvas2D::for_frame(328.0, 200.0);\nc.clear(CanvasColor::rgba(255, 255, 255, 255));\nc.set_stroke_style(StrokeStyle::new(12.0).with_join(LineJoin::Round).with_cap(LineCap::Round));\nc.set_stroke(CanvasColor::rgba(30, 110, 200, 255));\nlet mut zig = Path2D::new();\nzig.move_to(8.0, 60.0).line_to(48.0, 20.0).line_to(88.0, 60.0);\nc.stroke(&zig);\nlet (w, h) = c.size_px();\nlet pixels = c.get_image_data(0, 0, w, h);\nlet texture = TextureHandle::create(w, h, pixels.data)?;
let image = Md3Image::new(ImageSource::Texture(texture)).with_size(328.0, 200.0);",
);

/// The full page: one section per block, in order.
pub fn build_canvas_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(section(
        tr("Vector: paths, joins, caps, dashes, fill rules, gradients and arcs"),
        vector_canvas(),
    ));
    col.add_child(section(
        tr("Effects: blending, shadow, blur, layer, alpha mask and pattern"),
        effects_canvas(),
    ));
    col.add_child(section(
        tr("Bitmap: nearest, bilinear and bicubic; 9-slice"),
        bitmap_canvas(),
    ));
    col.add_child(section(
        tr("Text: fill, outline, path and LCD vs grayscale"),
        text_canvas(),
    ));
    Box::new(col)
}

/// The section title and the canvas below it.
fn section(title: &str, body: impl Widget + 'static) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(8.0);
    col.add_child(Label::new(title));
    col.add_child(body);
    col
}

/// Owner of a canvas texture: releases the texture when the page leaves the
/// tree (the `Md3Image` only keeps the id). It is not drawn and does not
/// animate. Nothing in it changes after mounting, so it joins the retained
/// contract with a remembered layout (otherwise it would keep the whole page
/// busy on every frame).
#[derive(Debug)]
struct CanvasTexture {
    id: WidgetId,
    texture: TextureHandle,
    retained: Retained,
}

impl CanvasTexture {
    fn new(texture: TextureHandle) -> Self {
        Self {
            id: WidgetId::next(),
            texture,
            retained: Retained::new(),
        }
    }
}

impl Drop for CanvasTexture {
    fn drop(&mut self) {
        self.texture.release();
    }
}

impl Widget for CanvasTexture {
    iron_engine_ui::retained_leaf!(retained);
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_width(CssValue::Dp(0.0))
            .with_height(CssValue::Dp(0.0));
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

/// Canvas of `w` × `h` dp at the window scale of the current frame. `draw`
/// paints over white on the compute executor (the CPU raster does not take
/// up the frame); the section reserves the height and mounts the texture
/// with the pixels in a later frame, one section per frame.
pub(crate) fn canvas_image(
    w: f32,
    h: f32,
    alt: &'static str,
    draw: impl FnOnce(&mut Canvas2D) + Send + 'static,
) -> Md3Deferred {
    canvas_image_over(w, h, alt, CanvasColor::rgba(255, 255, 255, 255), draw)
}

/// [`canvas_image`] with the background the raster starts from: transparent
/// (`rgba(0, 0, 0, 0)`) lets the page surface show through, so a drawing with
/// rounded corners has no white corners in the dark theme.
pub(crate) fn canvas_image_over(
    w: f32,
    h: f32,
    alt: &'static str,
    background: CanvasColor,
    draw: impl FnOnce(&mut Canvas2D) + Send + 'static,
) -> Md3Deferred {
    let scale = frame_scale_factor();
    Md3Deferred::background(
        move || {
            let mut c = Canvas2D::new(w, h, scale);
            c.clear(background);
            draw(&mut c);
            let (pw, ph) = c.size_px();
            (pw, ph, c.get_image_data(0, 0, pw, ph).data)
        },
        move |(pw, ph, pixels)| {
            Box::new(
                crate::demos::common::wide(canvas_texture(w, h, alt, pw, ph, pixels))
                    .with_label(alt),
            ) as Box<dyn Widget>
        },
    )
    .with_placeholder_height(h)
    .with_staggered(true)
}

/// The texture of the finished raster and the image that shows it.
fn canvas_texture(w: f32, h: f32, alt: &str, pw: u32, ph: u32, pixels: Vec<u8>) -> FlexContainer {
    let mut col = FlexContainer::col();
    match TextureHandle::create(pw, ph, pixels) {
        Ok(texture) => {
            col.add_child(CanvasTexture::new(texture));
            col.add_child(
                Md3Image::new(ImageSource::Texture(texture))
                    .with_size(w, h)
                    .with_fit(Fit::Fill)
                    .with_alt(alt),
            );
        }
        Err(error) => col.add_child(Label::new(if is_pt() {
            format!("Canvas indisponível: {error}")
        } else {
            format!("Canvas unavailable: {error}")
        })),
    }
    col
}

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
    p.ellipse(cx, cy, r, r, 0.0, 0.0, std::f32::consts::TAU, false);
    p
}

/// Pentagram in a single self-crossing outline (the even-odd rule shows the middle).
fn pentagram(cx: f32, cy: f32, r: f32) -> Path2D {
    use std::f32::consts::{FRAC_PI_2, TAU};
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

/// A board of `cells` × `cells` squares of `texel` pixels.
fn checker(texel: u32, cells: u32, a: [u8; 4], b: [u8; 4]) -> Option<Bitmap> {
    let size = texel * cells;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let on = ((x / texel) + (y / texel)).is_multiple_of(2);
            px.extend_from_slice(if on { &a } else { &b });
        }
    }
    Bitmap::from_premultiplied(size, size, px)
}

/// 8 × 8 gradient (red along x, green along y), straight RGBA.
fn gradient_bitmap() -> Option<Bitmap> {
    let size = 8u32;
    let span = size - 1;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            data.extend_from_slice(&[(x * 255 / span) as u8, (y * 255 / span) as u8, 200, 255]);
        }
    }
    let img = ImageData::from_rgba(size, size, data)?;
    Some(Bitmap::from_image_data(&img))
}

/// 24 × 24 button with a 6-texel border, for the 9-slice.
fn button_bitmap() -> Option<Bitmap> {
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
    let img = ImageData::from_rgba(size, size, data)?;
    Some(Bitmap::from_image_data(&img))
}

// ---------------------------------------------------------------- vector

fn vector_canvas() -> Md3Deferred {
    canvas_image(W, VECTOR_H, tr("Vector paths"), |c| {
        // Joins: zigzag with miter, round and bevel.
        for (i, join) in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel]
            .into_iter()
            .enumerate()
        {
            let x = 8.0 + i as f32 * 108.0;
            let mut zig = Path2D::new();
            zig.move_to(x, 60.0)
                .line_to(x + 40.0, 18.0)
                .line_to(x + 80.0, 60.0);
            c.set_stroke(CanvasColor::rgba(30, 110, 200, 255));
            c.set_stroke_style(StrokeStyle::new(12.0).with_join(join));
            c.stroke(&zig);
        }

        // Caps: lines with butt, round and square caps.
        for (i, cap) in [LineCap::Butt, LineCap::Round, LineCap::Square]
            .into_iter()
            .enumerate()
        {
            let y = 100.0 + i as f32 * 16.0;
            c.set_stroke(CanvasColor::rgba(200, 90, 30, 255));
            c.set_stroke_style(StrokeStyle::new(10.0).with_cap(cap));
            let mut line = Path2D::new();
            line.move_to(40.0, y).line_to(288.0, y);
            c.stroke(&line);
        }

        // Dashes: two patterns.
        c.set_stroke(CanvasColor::rgba(60, 60, 60, 255));
        c.set_stroke_style(StrokeStyle::new(3.0).with_dash(vec![12.0, 6.0], 0.0));
        let mut dash = Path2D::new();
        dash.move_to(8.0, 160.0).line_to(320.0, 160.0);
        c.stroke(&dash);
        c.set_stroke_style(
            StrokeStyle::new(4.0)
                .with_cap(LineCap::Round)
                .with_dash(vec![0.1, 8.0], 0.0),
        );
        let mut dots = Path2D::new();
        dots.move_to(8.0, 174.0).line_to(320.0, 174.0);
        c.stroke(&dots);

        // Fill rules: even-odd (left) vs non-zero (right).
        c.set_fill(CanvasColor::rgba(200, 90, 30, 255));
        c.set_fill_rule(FillRule::EvenOdd);
        c.fill(&pentagram(80.0, 255.0, 55.0));
        c.set_fill_rule(FillRule::NonZero);
        c.set_fill(CanvasColor::rgba(30, 140, 90, 255));
        c.fill(&pentagram(248.0, 255.0, 55.0));

        // Gradients: linear, radial and conic.
        c.set_fill(VectorPaint::Linear {
            from: (8.0, 330.0),
            to: (96.0, 330.0),
            stops: vec![stop(0.0, 255, 80, 80), stop(1.0, 80, 80, 255)],
        });
        c.fill(&rect_path(8.0, 330.0, 88.0, 56.0));
        c.set_fill(VectorPaint::Radial {
            center: (150.0, 358.0),
            radius: 28.0,
            stops: vec![stop(0.0, 255, 255, 180), stop(1.0, 200, 120, 20)],
        });
        c.fill(&circle_path(150.0, 358.0, 28.0));
        c.set_fill(VectorPaint::Conic {
            center: (272.0, 358.0),
            angle: 0.0,
            stops: vec![
                stop(0.0, 255, 0, 0),
                stop(0.33, 0, 255, 0),
                stop(0.66, 0, 0, 255),
                stop(1.0, 255, 0, 0),
            ],
        });
        c.fill(&circle_path(272.0, 358.0, 28.0));

        // Arcs: arc (partial circle), arc_to_svg and a rotated ellipse.
        c.set_stroke(CanvasColor::rgba(20, 20, 20, 255));
        c.set_stroke_style(StrokeStyle::new(3.0));
        let mut arc = Path2D::new();
        arc.arc(56.0, 418.0, 20.0, 0.0, std::f32::consts::PI * 1.5);
        c.stroke(&arc);
        let mut svg = Path2D::new();
        svg.move_to(104.0, 430.0);
        svg.arc_to_svg(40.0, 30.0, 0.0, true, true, 216.0, 430.0);
        c.stroke(&svg);
        c.set_fill(CanvasColor::rgba(120, 60, 160, 255));
        let mut ell = Path2D::new();
        ell.ellipse(
            280.0,
            418.0,
            26.0,
            14.0,
            std::f32::consts::PI / 8.0,
            0.0,
            std::f32::consts::TAU,
            false,
        );
        c.fill(&ell);
    })
}

// ---------------------------------------------------------------- effects

fn effects_canvas() -> Md3Deferred {
    canvas_image(W, EFFECTS_H, tr("Canvas effects"), |c| {
        // Blend modes: 24 cells of 6 × 4 (blue destination, orange source).
        for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
            let (col, row) = ((i % 6) as f32, (i / 6) as f32);
            let x = col * 54.6;
            let y = row * 36.0;
            c.set_blend_mode(BlendMode::SrcOver);
            c.set_fill(CanvasColor::rgba(40, 90, 220, 255));
            c.fill(&circle_path(x + 20.0, y + 18.0, 12.0));
            c.set_blend_mode(mode);
            c.set_fill(CanvasColor::rgba(250, 150, 30, 255));
            c.fill(&rect_path(x + 14.0, y + 8.0, 22.0, 20.0));
        }
        c.set_blend_mode(BlendMode::SrcOver);

        // Shadow: a card with an offset and an 8 dp blur.
        c.set_shadow(Some(Shadow::new(
            CanvasColor::rgba(0, 0, 0, 150),
            4.0,
            6.0,
            8.0,
        )));
        c.set_fill(CanvasColor::rgba(255, 255, 255, 255));
        let mut card = Path2D::new();
        card.round_rect(rect(16.0, 164.0, 140.0, 60.0), 12.0);
        c.fill(&card);
        c.set_shadow(None);

        // Blur filter (and, next to it, a grayscale color matrix).
        c.set_fill(CanvasColor::rgba(220, 40, 40, 255));
        c.set_filters(vec![CanvasFilter::Blur(3.0)]);
        c.fill(&circle_path(218.0, 194.0, 26.0));
        c.set_filters(vec![CanvasFilter::Color(ColorMatrix::grayscale(1.0))]);
        c.fill(&rect_path(262.0, 168.0, 50.0, 52.0));
        c.set_filters(Vec::new());

        // Layer with group opacity: two overlapping circles.
        c.save_layer(0.5, BlendMode::SrcOver, Vec::new());
        c.set_fill(CanvasColor::rgba(30, 30, 200, 255));
        c.fill(&circle_path(56.0, 272.0, 26.0));
        c.set_fill(CanvasColor::rgba(200, 30, 30, 255));
        c.fill(&circle_path(84.0, 272.0, 26.0));
        c.restore();

        // Alpha mask: a horizontal ramp over a solid rectangle.
        let ramp: Vec<u8> = (0..64u32)
            .flat_map(|x| [0, 0, 0, (x * 255 / 63) as u8])
            .collect();
        if let Some(ramp) = ImageData::from_rgba(64, 1, ramp) {
            let mask = Arc::new(Bitmap::from_image_data(&ramp));
            c.set_alpha_mask(Some((mask, rect(128.0, 248.0, 192.0, 52.0))));
            c.set_fill(CanvasColor::rgba(200, 40, 120, 255));
            c.fill(&rect_path(128.0, 248.0, 192.0, 52.0));
            c.set_alpha_mask(None);
        }

        // Repeated pattern in a rounded rectangle.
        if let Some(tiles) = checker(8, 2, [255, 255, 255, 255], [90, 150, 90, 255]) {
            c.set_fill(Pattern::repeat(Arc::new(tiles)));
            let mut round = Path2D::new();
            round.round_rect(rect(8.0, 318.0, 312.0, 50.0), 16.0);
            c.fill(&round);
        }
    })
}

// ---------------------------------------------------------------- bitmap

fn bitmap_canvas() -> Md3Deferred {
    canvas_image(W, BITMAP_H, tr("Bitmap scaling and 9-slice"), |c| {
        // Enlarging 8 × 8 to 100 × 100: nearest, bilinear and bicubic.
        let Some(grad) = gradient_bitmap() else {
            return;
        };
        for (i, filter) in [
            ImageFilter::Nearest,
            ImageFilter::Bilinear,
            ImageFilter::Bicubic,
        ]
        .into_iter()
        .enumerate()
        {
            c.set_image_filter(filter);
            c.draw_bitmap(
                &grad,
                rect(0.0, 0.0, 8.0, 8.0),
                rect(8.0 + i as f32 * 110.0, 8.0, 100.0, 100.0),
            );
        }
        c.set_image_filter(ImageFilter::Bilinear);

        // 9-slice of the button at three sizes (the 6 dp border does not stretch).
        let Some(button) = button_bitmap() else {
            return;
        };
        for (w, h, y) in [(120.0, 36.0, 124.0), (200.0, 50.0, 168.0)] {
            c.draw_nine_slice(&button, NineSlice::uniform(6.0), rect(8.0, y, w, h));
        }
        c.draw_nine_slice(
            &button,
            NineSlice::uniform(6.0),
            rect(220.0, 124.0, 100.0, 94.0),
        );
    })
}

// ---------------------------------------------------------------- text

fn text_canvas() -> Md3Deferred {
    canvas_image(W, TEXT_H, tr("Text on the canvas"), |c| {
        let mut ctx = CanvasText::new();
        let mut atlas = GlyphAtlas::new(2048);

        c.state_mut().font.size = 18.0;
        c.set_fill(CanvasColor::rgba(20, 20, 20, 255));
        c.fill_text(&mut ctx, &mut atlas, tr("Filled"), 8.0, 28.0);

        c.state_mut().font.size = 24.0;
        c.set_stroke(CanvasColor::rgba(30, 60, 180, 255));
        c.set_stroke_style(StrokeStyle::new(1.2));
        c.stroke_text(&mut ctx, &mut atlas, tr("Outline"), 8.0, 64.0);

        // LCD (subpixel RGB) vs grayscale, over an opaque background.
        c.state_mut().font.size = 16.0;
        c.set_fill(CanvasColor::rgba(20, 20, 20, 255));
        c.state_mut().lcd = Some(LcdOrder::Rgb);
        c.fill_text(&mut ctx, &mut atlas, tr("LCD RGB: sharp text"), 8.0, 94.0);
        c.state_mut().lcd = None;
        c.fill_text(&mut ctx, &mut atlas, tr("Grayscale: same text"), 8.0, 116.0);

        // Sub-pixel positions: the same word at x + 0, 0.25, 0.5 and 0.75.
        c.state_mut().font.size = 14.0;
        for (row, frac) in [0.0f32, 0.25, 0.5, 0.75].into_iter().enumerate() {
            let y = 142.0 + row as f32 * 16.0;
            c.fill_text(&mut ctx, &mut atlas, "Iron Engine", 8.0 + frac, y);
        }

        // Text on a path (upper arc).
        let mut arc = Path2D::new();
        arc.ellipse(
            164.0,
            272.0,
            150.0,
            62.0,
            0.0,
            std::f32::consts::PI * 1.1,
            std::f32::consts::PI * 1.9,
            false,
        );
        c.set_stroke(CanvasColor::rgba(220, 220, 230, 255));
        c.set_stroke_style(StrokeStyle::new(1.0));
        c.stroke(&arc);
        c.state_mut().font.size = 16.0;
        c.set_fill(CanvasColor::rgba(150, 40, 130, 255));
        c.fill_text_on_path(&mut ctx, &mut atlas, tr("Text on a curved path"), &arc, 0.0);

        c.state_mut().text_align = TextAlign::Start;
        c.state_mut().text_baseline = TextBaseline::Alphabetic;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner of a canvas texture never changes after mounting:
    /// it rests (before, it was never clean and held the page busy).
    #[test]
    fn a_canvas_texture_owner_rests() {
        let Ok(texture) = TextureHandle::create(4, 4, vec![255; 64]) else {
            return;
        };
        let mut col = FlexContainer::col();
        col.add_child(CanvasTexture::new(texture));
        col.add_child(Label::new("below"));
        let mut host = crate::demos::common::test_frame::RestHost::new(col);
        host.assert_rests("canvas texture");
    }
}
