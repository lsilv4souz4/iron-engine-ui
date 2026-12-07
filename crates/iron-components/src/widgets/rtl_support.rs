//! The one place where a widget's horizontal geometry is
//! mirrored for right-to-left text.
//!
//! A widget lays its items out once, from the left (the LTR geometry), and
//! passes the rectangles through [`mirror_rects`] with the container they
//! live in. Hit testing, paint and accessibility all read the mirrored
//! rectangles, so they cannot disagree. In LTR every function returns its
//! input unchanged (no arithmetic at all), so LTR stays pixel-identical.

use iron_engine_core::layout::engine::LayoutRect;

/// `r` reflected across the vertical axis of `container` when `rtl`:
/// the distance from the container's left edge becomes the distance from
/// its right edge. Unchanged in LTR.
pub(crate) fn mirror_rect(r: LayoutRect, container: LayoutRect, rtl: bool) -> LayoutRect {
    if !rtl {
        return r;
    }
    LayoutRect::new(
        container.x + container.width - (r.x - container.x) - r.width,
        r.y,
        r.width,
        r.height,
    )
}

/// Mirrors every rectangle of `rects` inside `container` (see
/// [`mirror_rect`]). The order is kept: item `i` stays at index `i`, now
/// counted from the right.
pub(crate) fn mirror_rects(rects: &mut [LayoutRect], container: LayoutRect, rtl: bool) {
    if !rtl {
        return;
    }
    for r in rects {
        *r = mirror_rect(*r, container, true);
    }
}

/// Owned form of [`mirror_rects`].
pub(crate) fn mirrored(
    mut rects: Vec<LayoutRect>,
    container: LayoutRect,
    rtl: bool,
) -> Vec<LayoutRect> {
    mirror_rects(&mut rects, container, rtl);
    rects
}

/// Corner radii `[top-left, top-right, bottom-right, bottom-left]` of a
/// shape mirrored horizontally: left and right corners swap, so the
/// connected (inner) corners of a group stay between its items.
pub(crate) fn mirror_radii<T: Copy>(radii: [T; 4], rtl: bool) -> [T; 4] {
    if !rtl {
        return radii;
    }
    let [tl, tr, br, bl] = radii;
    [tr, tl, bl, br]
}

/// Radii of a shape whose corners are the radius of `slot` (a `None` entry)
/// or a role of the corner scale (a `Some`), for a box `height` dp tall.
pub(crate) fn spec_radii(
    theme: &iron_engine_core::core::theme::ThemeManager,
    slot: md3_design::app_style::StyleSlot,
    height: f32,
    spec: [Option<md3_design::tokens::CornerRole>; 4],
) -> [f32; 4] {
    let base = theme.slot(slot, height).radii.to_array();
    let mut out = base;
    for (r, role) in out.iter_mut().zip(spec) {
        if let Some(role) = role {
            *r = theme.tokens().shape.radius(role, height);
        }
    }
    out
}

/// An x position reflected inside `container` (a point, no width).
pub(crate) fn mirror_x(x: f32, container: LayoutRect, rtl: bool) -> f32 {
    if !rtl {
        return x;
    }
    container.x + container.width - (x - container.x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ltr_returns_the_input_bit_for_bit() {
        let c = LayoutRect::new(10.3, 0.0, 200.7, 40.0);
        let r = LayoutRect::new(17.1, 3.0, 33.3, 20.0);
        let m = mirror_rect(r, c, false);
        assert_eq!(
            (m.x.to_bits(), m.width.to_bits()),
            (r.x.to_bits(), r.width.to_bits())
        );
        assert_eq!(
            mirror_radii([1.0, 2.0, 3.0, 4.0], false),
            [1.0, 2.0, 3.0, 4.0]
        );
        assert_eq!(mirror_x(17.0, c, false).to_bits(), 17.0_f32.to_bits());
    }

    #[test]
    fn rtl_reflects_inside_the_container() {
        let c = LayoutRect::new(100.0, 0.0, 300.0, 40.0);
        let mut rects = [
            LayoutRect::new(100.0, 0.0, 100.0, 40.0),
            LayoutRect::new(200.0, 0.0, 50.0, 40.0),
        ];
        mirror_rects(&mut rects, c, true);
        assert_eq!((rects[0].x, rects[0].width), (300.0, 100.0));
        assert_eq!((rects[1].x, rects[1].width), (250.0, 50.0));
        // Item 0 is now the rightmost.
        assert!(rects[0].x > rects[1].x);
        assert_eq!(
            mirror_radii([1.0, 2.0, 3.0, 4.0], true),
            [2.0, 1.0, 4.0, 3.0]
        );
        assert_eq!(mirror_x(110.0, c, true), 390.0);
    }
}
