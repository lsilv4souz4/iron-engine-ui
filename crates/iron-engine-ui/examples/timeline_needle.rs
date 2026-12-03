//! Playhead needle over a timeline with vector layers on the GPU.
//!
//! Pattern: the background (tracks, clips, thumbnails, ruler) is recorded **once**
//! in a cached [`VectorScene`], keyed by (width, height, theme revision).
//! The needle is recorded **once** as a narrow 12 dp strip (full height,
//! needle centered at x = 6) and, on each frame, is only repositioned with
//! `VectorHandle::paint_command`. This way the renderer repaints only the
//! needle strip, with nothing re-recorded per frame.
//!
//! cargo run --release -p iron-engine-ui --example timeline_needle
//! cargo run --release -p iron-engine-ui --example timeline_needle -- --measure
//!
//! `--measure` does not open a window: it runs 1000 frames of three strategies and prints
//! CPU µs per frame (recording + `paint_command`):
//! (a) records background and needle in a full scene on every frame;
//! (b) cached background + needle in a full scene re-recorded on every frame;
//! (c) cached background + needle strip only repositioned.

use std::cell::RefCell;
use std::hint::black_box;
use std::time::{Duration, Instant};

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::{frame_scale_factor, CssContext, CssValue};
use iron_engine_ui::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, PaintCommand, Path2D, VectorHandle, VectorScene,
};

/// Width of the needle strip (dp): 2 dp line + 10 dp head.
const NEEDLE_W: f32 = 12.0;
/// X position of the needle within the strip.
const NEEDLE_X: f32 = 6.0;
/// Playhead speed (dp/s); wraps back to the start when it passes the width.
const PX_PER_SEC: f32 = 120.0;

/// Background colors, taken from the theme scheme.
#[derive(Clone, Copy)]
struct Palette {
    face: CanvasColor,
    ruler: CanvasColor,
}

fn palette(theme: &ThemeManager) -> Palette {
    let s = theme.scheme();
    Palette {
        face: CanvasColor::from_argb(s.surface_container.0),
        ruler: CanvasColor::from_argb(s.on_surface_variant.0),
    }
}

/// Red needle: line of `h` dp at `x` and a triangular head at the top.
fn draw_needle(c: &mut Canvas2D, x: f32, h: f32) {
    let red = CanvasColor::rgba(240, 70, 60, 255);
    c.stroke_line((x, 0.0), (x, h), 2.0, red);
    let mut head = Path2D::new();
    head.move_to(x - 5.0, 0.0)
        .line_to(x + 5.0, 0.0)
        .line_to(x, 10.0)
        .close();
    c.fill_path(&head, red);
}

/// Static background: ruler, tracks, clips and thumbnails. Recorded once.
fn record_background(w: f32, h: f32, scale: f32, p: &Palette) -> VectorScene {
    let mut c = Canvas2D::recording(w, h, scale);
    c.fill_rect(LayoutRect::new(0.0, 0.0, w, h), p.face);
    c.fill_rect(
        LayoutRect::new(0.0, 0.0, w, 28.0),
        CanvasColor::rgba(36, 38, 46, 255),
    );
    for i in 0..(w / 5.0) as u32 {
        let x = i as f32 * 5.0;
        let tall = i % 10 == 0;
        c.stroke_line(
            (x + 0.5, if tall { 8.0 } else { 18.0 }),
            (x + 0.5, 28.0),
            1.0,
            p.ruler,
        );
    }
    let track_h = (h - 32.0) / 8.0;
    let slot = (w - 4.0) / 25.0;
    for t in 0..8u32 {
        let y = 32.0 + t as f32 * track_h;
        c.fill_rect(
            LayoutRect::new(0.0, y, w, track_h - 2.0),
            CanvasColor::rgba(30, 32, 40, 255),
        );
        for k in 0..25u32 {
            let x = 2.0 + k as f32 * slot;
            let clip_w = slot - 4.0;
            let clip = LayoutRect::new(x, y + 2.0, clip_w, track_h - 6.0);
            let hue = ((t * 25 + k) * 37 % 255) as u8;
            c.fill_rect(clip, CanvasColor::rgba(hue, 90, 200 - hue / 2, 255));
            // Thumbnails: 4 frames per clip.
            let cell = (clip_w - 4.0) / 4.0;
            for f in 0..4u32 {
                let thumb = LayoutRect::new(x + 2.0 + f as f32 * cell, y + 4.0, cell - 2.0, 14.0);
                c.fill_rect(
                    thumb,
                    CanvasColor::rgba(hue / 2, 60 + f as u8 * 20, 90, 255),
                );
            }
        }
    }
    c.finish_recording()
        .unwrap_or_else(|| VectorScene::new(w, h))
}

/// Needle strip: 12 dp wide, full height, needle at x = 6. Recorded once.
fn record_needle_strip(h: f32, scale: f32) -> VectorScene {
    let mut c = Canvas2D::recording(NEEDLE_W, h, scale);
    draw_needle(&mut c, NEEDLE_X, h);
    c.finish_recording()
        .unwrap_or_else(|| VectorScene::new(NEEDLE_W, h))
}

/// Needle in a full scene, re-recorded on every frame (strategies a and b).
fn record_needle_full(w: f32, h: f32, scale: f32, x: f32) -> VectorScene {
    let mut c = Canvas2D::recording(w, h, scale);
    draw_needle(&mut c, x, h);
    c.finish_recording()
        .unwrap_or_else(|| VectorScene::new(w, h))
}

/// Cache entry: the key says when the scene must be re-recorded.
#[derive(Debug)]
struct Cached<K> {
    key: K,
    handle: VectorHandle,
}

#[derive(Debug)]
struct Timeline {
    id: WidgetId,
    w: f32,
    h: f32,
    playhead: f32,
    background: RefCell<Option<Cached<(u32, u32, u64)>>>,
    needle: RefCell<Option<Cached<(u32, u64)>>>,
}

impl Timeline {
    fn new(w: f32, h: f32) -> Self {
        Self {
            id: WidgetId::next(),
            w,
            h,
            playhead: 0.0,
            background: RefCell::new(None),
            needle: RefCell::new(None),
        }
    }
}

impl Widget for Timeline {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_width(CssValue::Dp(self.w))
            .with_height(CssValue::Dp(self.h));
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _instances: &mut Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
    ) {
    }

    fn requires_ordered_paint(&self) -> bool {
        true
    }

    /// The playhead changes on every frame: the widget is painted on every frame.
    fn retains_paint(&self) -> bool {
        false
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.playhead = (self.playhead + PX_PER_SEC * dt) % self.w;
        true
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[iron_engine_core::scene::instance::GpuPrimitiveInstance],
        text: &[iron_engine_core::core::widget::TextDrawCommand],
        overlay: bool,
        out: &mut Vec<PaintCommand>,
    ) {
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
        if overlay {
            return;
        }
        let scale = frame_scale_factor();
        let revision = theme.revision();

        let bg_key = (rect.width.to_bits(), rect.height.to_bits(), revision);
        let mut bg = self.background.borrow_mut();
        if !matches!(bg.as_ref(), Some(b) if b.key == bg_key) {
            let scene = record_background(rect.width, rect.height, scale, &palette(theme));
            *bg = Some(Cached {
                key: bg_key,
                handle: scene.into_handle(),
            });
        }
        if let Some(b) = bg.as_ref() {
            if let Some(cmd) = b.handle.paint_command(rect, clip) {
                out.push(cmd);
            }
        }

        let needle_key = (rect.height.to_bits(), revision);
        let mut needle = self.needle.borrow_mut();
        if !matches!(needle.as_ref(), Some(n) if n.key == needle_key) {
            *needle = Some(Cached {
                key: needle_key,
                handle: record_needle_strip(rect.height, scale).into_handle(),
            });
        }
        if let Some(n) = needle.as_ref() {
            let at = LayoutRect::new(
                rect.x + self.playhead - NEEDLE_X,
                rect.y,
                NEEDLE_W,
                rect.height,
            );
            if let Some(cmd) = n.handle.paint_command(at, clip) {
                out.push(cmd);
            }
        }
    }
}

/// Measures µs per frame without opening a window, at 1280x300 dp, with three strategies.
fn measure() {
    const N: u32 = 1000;
    let (w, h) = (1280.0_f32, 300.0_f32);
    let p = Palette {
        face: CanvasColor::rgba(30, 33, 40, 255),
        ruler: CanvasColor::rgba(150, 150, 160, 255),
    };
    let rect = LayoutRect::new(0.0, 0.0, w, h);
    let cached_bg = record_background(w, h, 1.0, &p).into_handle();
    let strip = record_needle_strip(h, 1.0).into_handle();
    let playhead = |i: u32| (i as f32 * 2.0) % w;

    let mut sink = 0usize;

    let t = Instant::now();
    for i in 0..N {
        let bg = record_background(w, h, 1.0, &p).into_handle();
        let needle = record_needle_full(w, h, 1.0, playhead(i)).into_handle();
        sink += usize::from(bg.paint_command(rect, rect).is_some());
        sink += usize::from(needle.paint_command(rect, rect).is_some());
    }
    let full = t.elapsed();

    let t = Instant::now();
    for i in 0..N {
        let needle = record_needle_full(w, h, 1.0, playhead(i)).into_handle();
        sink += usize::from(cached_bg.paint_command(rect, rect).is_some());
        sink += usize::from(needle.paint_command(rect, rect).is_some());
    }
    let layered = t.elapsed();

    let t = Instant::now();
    for i in 0..N {
        let at = LayoutRect::new(playhead(i) - NEEDLE_X, 0.0, NEEDLE_W, h);
        sink += usize::from(cached_bg.paint_command(rect, rect).is_some());
        sink += usize::from(strip.paint_command(at, rect).is_some());
    }
    let moved = t.elapsed();
    black_box(sink);

    let per = |d: Duration| d.as_secs_f64() * 1e6 / f64::from(N);
    println!("timeline_needle --measure (N = {N} frames, {w}x{h} dp, release)");
    println!(
        "  (a) background + needle recorded on every frame:   {:.2} us/frame",
        per(full)
    );
    println!(
        "  (b) cached background + needle in a full scene:   {:.2} us/frame",
        per(layered)
    );
    println!(
        "  (c) cached background + strip only repositioned: {:.2} us/frame",
        per(moved)
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|a| a == "--measure") {
        measure();
        return Ok(());
    }
    WinitApp::new("Timeline (needle)", 1280, 300)
        .with_root(Timeline::new(1280.0, 300.0))
        .run()
}
