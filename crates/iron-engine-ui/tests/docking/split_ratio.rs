//! The proportion of a split is always a finite
//! number inside the one limit of the view. A NaN or infinite proportion used
//! to pass the clamp unchanged (`f32::clamp` keeps NaN) and reached the flex
//! layout of both panes.
use iron_engine_core::docking::SplitAxis;
use iron_engine_ui::{docking::DockSplitView, prelude::*};

fn split() -> DockSplitView {
    DockSplitView::new(
        SplitAxis::Horizontal,
        Box::new(Md3Text::new("a")),
        Box::new(Md3Text::new("b")),
    )
}

#[test]
fn a_non_finite_ratio_is_refused_and_the_default_kept() {
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let view = split().with_ratio(value);
        assert!(
            view.ratio.is_finite(),
            "ratio {value} left the split as {}",
            view.ratio
        );
        assert_eq!(view.ratio, 0.5, "a refused ratio falls back to the default");
    }
}

#[test]
fn a_finite_ratio_is_kept_inside_the_one_limit() {
    assert_eq!(split().with_ratio(0.3).ratio, 0.3);
    assert_eq!(split().with_ratio(-1.0).ratio, 0.05);
    assert_eq!(split().with_ratio(2.0).ratio, 0.95);
}
