//! Image destination rectangle with invalid sizes.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::image::{fit_rect_aligned, Fit, ImageAlignment};
use iron_engine_core::layout::LayoutRect;

#[test]
fn nan_or_infinite_sizes_give_an_empty_rect() {
    let bounds = LayoutRect::new(0.0, 0.0, 100.0, 50.0);
    for (iw, ih) in [
        (f32::NAN, 10.0),
        (10.0, f32::INFINITY),
        (f32::NAN, f32::NAN),
    ] {
        let r = fit_rect_aligned(Fit::Contain, ImageAlignment::CENTER, bounds, iw, ih);
        assert_eq!(r, LayoutRect::default(), "{iw} x {ih}");
    }
    let nan_bounds = LayoutRect::new(0.0, 0.0, f32::NAN, 50.0);
    let r = fit_rect_aligned(Fit::Cover, ImageAlignment::CENTER, nan_bounds, 10.0, 10.0);
    assert_eq!(r, LayoutRect::default());
    // Tamanhos válidos continuam iguais.
    let ok = fit_rect_aligned(Fit::Contain, ImageAlignment::CENTER, bounds, 20.0, 20.0);
    assert_eq!((ok.width, ok.height), (50.0, 50.0));
}
