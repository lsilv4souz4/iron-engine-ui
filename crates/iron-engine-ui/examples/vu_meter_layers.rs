//! S-08: VU meter with vector layers on the GPU.
//!
//! * Static background (face, arc, ticks, peak zone) recorded **once** in a cached
//!   [`VectorScene`]. It is re-recorded only when the size or the theme change
//!   (`ThemeManager::revision`).
//! * Needle recorded **on every frame** in a separate small scene.
//! * Both layers come out as `PaintCommand::Vector` in `ordered_paint`, which
//!   is the path the widget asks for with `requires_ordered_paint`.
//!
//! cargo run --release -p iron-engine-ui --example vu_meter_layers
//! cargo run --release -p iron-engine-ui --example vu_meter_layers -- --measure
//!
//! `--measure` does not open a window: it runs 1000 frames of (a) recording background and
//! needle and (b) cached background with only the needle, and prints µs per frame.

use std::cell::RefCell;
use std::hint::black_box;
use std::time::Instant;

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::{frame_scale_factor, CssContext, CssValue};
use iron_engine_ui::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, LineCap, PaintCommand, Path2D, StrokeStyle, VectorHandle, VectorPaint,
    VectorScene,
};

/// Angle (rad, y down) of the meter's zero: bottom left corner.
const START: f32 = std::f32::consts::PI * 0.75;
/// Angle of full scale: bottom right corner (sweeps over the top).
const END: f32 = std::f32::consts::PI * 2.25;

/// Layer colors, taken from the theme scheme.
#[derive(Clone, Copy)]
struct Palette {
    face: CanvasColor,
    arc: CanvasColor,
    tick: CanvasColor,
    peak: CanvasColor,
    needle: CanvasColor,
}

fn angle(v: f32) -> f32 {
    START + (END - START) * v.clamp(0.0, 1.0)
}

fn dial_geometry(w: f32, h: f32) -> (f32, f32, f32) {
    let cx = w * 0.5;
    let cy = h * 0.9;
    let r = (w * 0.45).min(h * 0.85);
    (cx, cy, r)
}

/// Static background: face, arc, ticks and peak zone. Recorded once.
fn record_background(w: f32, h: f32, scale: f32, p: &Palette) -> VectorScene {
    let mut c = Canvas2D::recording(w, h, scale);
    c.fill_rect(
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: w,
            height: h,
        },
        p.face,
    );
    let (cx, cy, r) = dial_geometry(w, h);
    let mut arc = Path2D::new();
    arc.arc(cx, cy, r, START, END);
    c.stroke_path(&arc, &StrokeStyle::new(2.0), &VectorPaint::Solid(p.arc));
    let mut peak = Path2D::new();
    peak.arc(cx, cy, r, angle(0.8), angle(1.0));
    c.stroke_path(
        &peak,
        &StrokeStyle::new(5.0).with_cap(LineCap::Butt),
        &VectorPaint::Solid(p.peak),
    );
    for i in 0..=10u32 {
        let a = angle(i as f32 / 10.0);
        let (sin, cos) = a.sin_cos();
        let major = i % 5 == 0;
        let inner = r * if major { 0.78 } else { 0.86 };
        c.stroke_line(
            (cx + inner * cos, cy + inner * sin),
            (cx + r * 0.95 * cos, cy + r * 0.95 * sin),
            if major { 2.0 } else { 1.0 },
            p.tick,
        );
    }
    c.finish_recording()
        .unwrap_or_else(|| VectorScene::new(w, h))
}

/// Needle and hub: small scene re-recorded on every frame.
fn record_needle(w: f32, h: f32, scale: f32, value: f32, p: &Palette) -> VectorScene {
    let mut c = Canvas2D::recording(w, h, scale);
    let (cx, cy, r) = dial_geometry(w, h);
    let (sin, cos) = angle(value).sin_cos();
    c.stroke_line(
        (cx, cy),
        (cx + r * 0.92 * cos, cy + r * 0.92 * sin),
        2.5,
        p.needle,
    );
    c.fill_circle(cx, cy, 5.0, p.needle);
    c.finish_recording()
        .unwrap_or_else(|| VectorScene::new(w, h))
}

/// Background cache: the key is the size and the theme revision.
#[derive(Debug)]
struct Background {
    key: (u32, u32, u64),
    handle: VectorHandle,
}

#[derive(Debug)]
struct VuMeter {
    id: WidgetId,
    w: f32,
    h: f32,
    phase: f32,
    value: f32,
    background: RefCell<Option<Background>>,
}

impl VuMeter {
    fn new(w: f32, h: f32) -> Self {
        Self {
            id: WidgetId::next(),
            w,
            h,
            phase: 0.0,
            value: 0.0,
            background: RefCell::new(None),
        }
    }
}

fn palette(theme: &ThemeManager) -> Palette {
    let s = theme.scheme();
    Palette {
        face: CanvasColor::from_argb(s.surface_container.0),
        arc: CanvasColor::from_argb(s.outline.0),
        tick: CanvasColor::from_argb(s.on_surface_variant.0),
        peak: CanvasColor::from_argb(s.error.0),
        needle: CanvasColor::from_argb(s.primary.0),
    }
}

impl Widget for VuMeter {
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

    /// The needle changes without a dirty mark: the widget is painted on every frame.
    fn retains_paint(&self) -> bool {
        false
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.phase += dt;
        self.value = 0.5 + 0.5 * (self.phase * 1.7).sin();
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
        let key = (
            rect.width.to_bits(),
            rect.height.to_bits(),
            theme.revision(),
        );
        let mut cache = self.background.borrow_mut();
        if !matches!(cache.as_ref(), Some(b) if b.key == key) {
            let scene = record_background(
                rect.width,
                rect.height,
                frame_scale_factor(),
                &palette(theme),
            );
            *cache = Some(Background {
                key,
                handle: scene.into_handle(),
            });
        }
        if let Some(bg) = cache.as_ref() {
            if let Some(cmd) = bg.handle.paint_command(rect, clip) {
                out.push(cmd);
            }
        }
        let needle = record_needle(
            rect.width,
            rect.height,
            frame_scale_factor(),
            self.value,
            &palette(theme),
        )
        .into_handle();
        if let Some(cmd) = needle.paint_command(rect, clip) {
            out.push(cmd);
        }
    }
}

/// Measures µs per frame without opening a window: (a) records background and needle on every
/// frame; (b) uses the cached background and records only the needle.
fn measure() {
    const N: u32 = 1000;
    let (w, h) = (240.0_f32, 160.0_f32);
    let p = Palette {
        face: CanvasColor::rgba(30, 33, 40, 255),
        arc: CanvasColor::rgba(150, 150, 160, 255),
        tick: CanvasColor::rgba(200, 200, 210, 255),
        peak: CanvasColor::rgba(220, 60, 60, 255),
        needle: CanvasColor::rgba(90, 180, 255, 255),
    };
    let rect = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: w,
        height: h,
    };
    let cached = record_background(w, h, 1.0, &p).into_handle();

    let mut sink = 0usize;
    let t = Instant::now();
    for i in 0..N {
        let v = i as f32 / N as f32;
        let bg = record_background(w, h, 1.0, &p).into_handle();
        let needle = record_needle(w, h, 1.0, v, &p).into_handle();
        sink += usize::from(bg.paint_command(rect, rect).is_some());
        sink += usize::from(needle.paint_command(rect, rect).is_some());
    }
    let full = t.elapsed();

    let t = Instant::now();
    for i in 0..N {
        let v = i as f32 / N as f32;
        let needle = record_needle(w, h, 1.0, v, &p).into_handle();
        sink += usize::from(cached.paint_command(rect, rect).is_some());
        sink += usize::from(needle.paint_command(rect, rect).is_some());
    }
    let layered = t.elapsed();
    black_box(sink);

    let per = |d: std::time::Duration| d.as_secs_f64() * 1e6 / f64::from(N);
    println!("vu_meter_layers --measure (N = {N} quadros, {w}x{h} dp, release)");
    println!(
        "  (a) fundo + ponteiro gravados a cada quadro: {:.2} us/quadro",
        per(full)
    );
    println!(
        "  (b) fundo em cache + ponteiro:               {:.2} us/quadro",
        per(layered)
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|a| a == "--measure") {
        measure();
        return Ok(());
    }
    WinitApp::new("Medidor VU (camadas)", 480, 320)
        .with_root(VuMeter::new(360.0, 240.0))
        .run()
}
