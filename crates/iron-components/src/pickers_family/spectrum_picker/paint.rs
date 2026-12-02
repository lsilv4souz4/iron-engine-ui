//! Paint helpers shared by the parts: the local `shape()` primitive, the
//! marker thumb, the opacity checkerboard, the canvas color and the arrow-key
//! step.
//! Split out of `spectrum_picker.rs`; every public item keeps its
//! `crate::widgets::spectrum_picker` path.

use super::*;

pub(super) fn shape(
    bounds: LayoutRect,
    clip: LayoutRect,
    radius: f32,
    fill: Argb,
    border: Argb,
    width: f32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: bounds.to_array(),
        clip_bounds: clip.to_array(),
        corner_radii: [radius; 4],
        bg_color: fill.to_linear_f32_rgba(),
        border_color: border.to_linear_f32_rgba(),
        notch_data: [0.0, 0.0, width, 0.0],
        ..Default::default()
    }
}

/// Round marker: white ring with a dark outline (contrast on any color).
pub(super) fn thumb(
    out: &mut Vec<GpuPrimitiveInstance>,
    cx: f32,
    cy: f32,
    fill: Argb,
    clip: LayoutRect,
) {
    let outer = THUMB_RADIUS + 1.0;
    out.push(shape(
        LayoutRect::new(cx - outer, cy - outer, outer * 2.0, outer * 2.0),
        clip,
        outer,
        Argb::TRANSPARENT,
        Argb::from_argb(0x99, 0, 0, 0),
        1.0,
    ));
    out.push(shape(
        LayoutRect::new(
            cx - THUMB_RADIUS,
            cy - THUMB_RADIUS,
            THUMB_RADIUS * 2.0,
            THUMB_RADIUS * 2.0,
        ),
        clip,
        THUMB_RADIUS,
        fill,
        Argb::from_rgb(255, 255, 255),
        3.0,
    ));
}

/// Checkerboard behind transparent colors, in primitives (small areas).
pub(super) fn checker(
    out: &mut Vec<GpuPrimitiveInstance>,
    r: LayoutRect,
    clip: LayoutRect,
    theme: &ThemeManager,
) {
    let s = theme.scheme();
    out.push(shape(r, clip, 0.0, s.surface, Argb::TRANSPARENT, 0.0));
    let clip = clip.intersect(r);
    let cols = (r.width / CHECKER).ceil() as usize;
    let rows = (r.height / CHECKER).ceil() as usize;
    for row in 0..rows {
        for col in (row % 2..cols).step_by(2) {
            out.push(shape(
                LayoutRect::new(
                    r.x + col as f32 * CHECKER,
                    r.y + row as f32 * CHECKER,
                    CHECKER,
                    CHECKER,
                ),
                clip,
                0.0,
                s.outline_variant,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
    }
}

pub(super) fn canvas_color(argb: Argb) -> CanvasColor {
    CanvasColor::from_argb(argb.0)
}

pub(super) fn key_step(event: &DomEvent) -> Option<(u32, bool)> {
    match event.kind {
        DomEventKind::KeyDown {
            key_code,
            shift,
            ctrl: false,
            alt: false,
        } => Some((key_code, shift)),
        _ => None,
    }
}
