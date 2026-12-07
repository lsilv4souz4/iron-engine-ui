//! The Material primitive of a themed surface.

use crate::core::theme::ThemeManager;
use crate::layout::engine::LayoutRect;
use crate::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::{ResolvedSlot, StyleOverride, StyleSlot};

/// The Material primitive of a resolved slot: fill (alpha scaled by `fade`),
/// border, radii and the elevation shadow of the theme.
pub fn paint_surface(
    theme: &ThemeManager,
    r: &ResolvedSlot,
    bounds: LayoutRect,
    clip: LayoutRect,
    fade: f32,
) -> GpuPrimitiveInstance {
    let mut bg = r.fill.to_linear_f32_rgba();
    bg[3] *= fade;
    let mut p = GpuPrimitiveInstance {
        bounds: bounds.to_array(),
        clip_bounds: clip.to_array(),
        corner_radii: r.radii.to_array(),
        bg_color: bg,
        ..Default::default()
    };
    if let Some((color, width)) = r.border {
        let mut c = color.to_linear_f32_rgba();
        c[3] *= fade;
        p.border_color = c;
        p.notch_data[2] = width;
    }
    p.with_elevation_config(r.elevation, &theme.tokens().elevation)
}

/// The primitive of `slot` (with `local` over the theme) for a `bounds` box, or
/// `None` when the slot paints nothing there (no fill, no border and no elevation): a themed container
/// whose built-in look is "nothing" adds no primitive until the theme asks.
pub fn themed_surface(
    theme: &ThemeManager,
    slot: StyleSlot,
    local: &StyleOverride,
    bounds: LayoutRect,
    clip: LayoutRect,
) -> Option<GpuPrimitiveInstance> {
    let r = theme.slot_with(slot, bounds.height, local);
    let visible = r.fill.a() > 0
        || r.border.is_some()
        || r.elevation != md3_design::tokens::Elevation::Level0;
    visible.then(|| paint_surface(theme, &r, bounds, clip, 1.0))
}
