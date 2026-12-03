//! Painting and animation shared by the progress generations.
//!
//! `extras.rs` (`Md3LinearProgress`/`Md3CircularProgress`, which also paint
//! the `Md3ProgressIndicator` from `progress.rs`) and `progress_indicator.rs` (the
//! expressive indicators) draw through the same primitives from here: bar with
//! rounded corners and round dot. The colors, cycles and geometry of
//! each generation remain their own, so that no pixel changes.

use md3_design::color::Argb;

use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::shape;

/// Filled bar with corners of radius `radius`, without a border.
// Shared with iron-components.
#[doc(hidden)]
pub fn progress_bar(
    bounds: LayoutRect,
    clip: LayoutRect,
    radius: f32,
    color: Argb,
) -> GpuPrimitiveInstance {
    shape(bounds, clip, [radius; 4], color, Argb::TRANSPARENT, 0.0)
}

/// Round dot of diameter `d` centered at (`cx`, `cy`).
// Shared with iron-components.
#[doc(hidden)]
pub fn progress_dot(
    cx: f32,
    cy: f32,
    d: f32,
    clip: LayoutRect,
    color: Argb,
) -> GpuPrimitiveInstance {
    progress_bar(
        LayoutRect::new(cx - d * 0.5, cy - d * 0.5, d, d),
        clip,
        d * 0.5,
        color,
    )
}

/// Advances the phase (0..1) of an indeterminate indicator with a cycle of `cycle`
/// seconds. When stopped (determinate, reduced motion or invalid `dt`)
/// it returns false and does not request another frame.
// Shared with iron-components.
#[doc(hidden)]
pub fn advance_phase(
    phase: &mut f32,
    dt: f32,
    cycle: f32,
    reduced_motion: bool,
    determinate: bool,
) -> bool {
    if reduced_motion || determinate || !dt.is_finite() || dt <= 0.0 {
        return false;
    }
    *phase = (*phase + dt / cycle).rem_euclid(1.0);
    true
}
