//! Hit test of widget boxes and clip geometry.

use super::*;

/// Whether `inner` lies wholly inside `outer`.
fn encloses(outer: &LayoutRect, inner: &LayoutRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

impl InteractionManager {
    /// Runs hit testing to find the deepest widget with the highest Z-index under the point.
    pub fn hit_test(boxes: &[WidgetHitBox], point: LogicalPoint) -> Option<&WidgetHitBox> {
        // Find the candidate under the point with the highest z_layer; on a tie,
        // the last drawn wins. Walk from the last drawn to the first: the first
        // hit in a layer already beats all earlier boxes of the same layer, so
        // only boxes of a strictly higher layer still need the test (which
        // inverts matrices and walks clips).
        let mut best: Option<&WidgetHitBox> = None;
        for hb in boxes.iter().rev() {
            if best.is_some_and(|b| hb.z_layer <= b.z_layer) {
                continue;
            }
            if Self::box_contains(hb, point) {
                best = Some(hb);
            }
        }
        best
    }

    /// Hit test for the current pointer: [`hit_test`] for a mouse or pen. For
    /// touch ([`InteractionManager::touch_input`]), a press that lands on no
    /// focusable box goes to the nearest focusable box (same or higher layer)
    /// whose rectangle, grown to [`TOUCH_TARGET_DP`] on each side around its
    /// center, holds the point. Boxes with an affine geometry keep their
    /// exact shape. The widget's drawing does not change.
    ///
    /// [`hit_test`]: Self::hit_test
    pub fn pointer_hit<'a>(
        &self,
        boxes: &'a [WidgetHitBox],
        point: LogicalPoint,
    ) -> Option<&'a WidgetHitBox> {
        let exact = Self::hit_test(boxes, point);
        if !self.touch_input {
            return exact;
        }
        // A focusable drawing under the point keeps the press, unless
        // it is a container of the grown target (a scroll area or a
        // clickable card around a button): growth reaches over what lies
        // under the target, never over a neighbour's drawing.
        let container = exact.filter(|h| h.is_focusable).map(|h| h.rect);
        let floor = exact.map_or(0, |h| h.z_layer);
        let mut best: Option<(&WidgetHitBox, f32)> = None;
        for hb in boxes.iter().rev() {
            let r = hb.rect;
            if !hb.is_focusable
                || exact.is_some_and(|e| std::ptr::eq(e, hb))
                || container.is_some_and(|c| !encloses(&c, &r))
                || hb.geometry.is_some()
                || hb.z_layer < floor
                || (r.width >= TOUCH_TARGET_DP && r.height >= TOUCH_TARGET_DP)
            {
                continue;
            }
            let grown = touch_area(r);
            let (cx, cy) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
            if !grown.contains_point(point.x, point.y) || !hb.clip.contains_point(point.x, point.y)
            {
                continue;
            }
            let d = (point.x - cx).hypot(point.y - cy);
            if best
                .is_none_or(|(b, bd)| hb.z_layer > b.z_layer || (hb.z_layer == b.z_layer && d < bd))
            {
                best = Some((hb, d));
            }
        }
        best.map(|(hb, _)| hb).or(exact)
    }

    /// Every hit box under `point`, topmost first (the order [`hit_test`]
    /// ranks them: z layer, then the last drawn), at most `max`, one per
    /// widget. The first is the box `hit_test` returns. The telemetry uses it
    /// to describe what was under a click; it is not on the input path.
    ///
    /// [`hit_test`]: Self::hit_test
    pub fn hits_at(boxes: &[WidgetHitBox], point: LogicalPoint, max: usize) -> Vec<&WidgetHitBox> {
        let mut hits: Vec<(usize, &WidgetHitBox)> = boxes
            .iter()
            .enumerate()
            .filter(|(_, hb)| Self::box_contains(hb, point))
            .collect();
        hits.sort_by_key(|(idx, hb)| std::cmp::Reverse((hb.z_layer, *idx)));
        let mut out: Vec<&WidgetHitBox> = Vec::new();
        for (_, hb) in hits {
            if out.len() >= max {
                break;
            }
            if !out.iter().any(|seen| seen.id == hb.id) {
                out.push(hb);
            }
        }
        out
    }

    fn box_contains(hb: &WidgetHitBox, point: LogicalPoint) -> bool {
        let local = hb
            .geometry
            .as_ref()
            .and_then(|g| g.matrix.inverse())
            .map(|m| m.point(point.x, point.y));
        let [x, y] = local.unwrap_or([point.x, point.y]);
        hb.geometry
            .as_ref()
            .is_none_or(|g| local.is_some() && g.clips.iter().all(|c| c.contains(point.x, point.y)))
            && hb.clip.contains_point(x, y)
            && hb.rect.contains_point(x, y)
    }
}

#[derive(Debug, Clone, PartialEq)]
/// Exact geometry of a hit box: an affine matrix and its transform clips.
pub struct HitGeometry {
    /// Affine matrix from the widget to the window.
    pub matrix: crate::scene::Affine2,
    /// Transform clips inherited from the ancestors.
    pub clips: Vec<crate::scene::TransformClip>,
}

impl WidgetHitBox {
    /// Exact convex polygon after affine ancestor clipping, in window coordinates.
    pub fn visible_polygon(&self) -> Vec<[f32; 2]> {
        use crate::scene::{
            transform::{intersect_polygon, rect_polygon},
            Affine2,
        };
        let matrix = self
            .geometry
            .as_ref()
            .map_or(Affine2::IDENTITY, |g| g.matrix);
        let mut polygon = rect_polygon(self.rect.intersect(self.clip), matrix);
        if let Some(geometry) = &self.geometry {
            if geometry.clips.len() > 32 {
                return Vec::new();
            }
            for clip in &geometry.clips {
                polygon = intersect_polygon(&polygon, &rect_polygon(clip.rect, clip.transform));
                if polygon.is_empty() {
                    break;
                }
            }
        }
        polygon
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Affine2, TransformClip};

    /// Previous version (scans and tests every box), reference for the equivalence test
    /// and the micro-benchmark.
    fn hit_test_linear(boxes: &[WidgetHitBox], point: LogicalPoint) -> Option<&WidgetHitBox> {
        boxes
            .iter()
            .enumerate()
            .filter(|(_, hb)| InteractionManager::box_contains(hb, point))
            .max_by_key(|(idx, hb)| (hb.z_layer, *idx))
            .map(|(_, hb)| hb)
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
        LayoutRect {
            x,
            y,
            width,
            height,
        }
    }

    /// Pseudo-random boxes with layers, clips and a few transforms.
    fn boxes(n: usize, layers: u32, seed: u64) -> Vec<WidgetHitBox> {
        let mut s = seed | 1;
        let mut next = move |m: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % m
        };
        (0..n)
            .map(|i| {
                let r = rect(
                    next(800) as f32,
                    next(600) as f32,
                    1.0 + next(300) as f32,
                    1.0 + next(300) as f32,
                );
                let geometry = (next(5) == 0).then(|| HitGeometry {
                    matrix: Affine2([1.0, 0.0, 0.0, 1.0, next(50) as f32, next(50) as f32]),
                    clips: vec![TransformClip {
                        rect: rect(0.0, 0.0, 900.0, 700.0),
                        transform: Affine2::IDENTITY,
                    }],
                });
                WidgetHitBox {
                    geometry,
                    id: WidgetId(i as u64 % (n as u64 / 2 + 1)),
                    rect: r,
                    clip: rect(0.0, 0.0, 1000.0, 1000.0),
                    z_layer: next(u64::from(layers)) as u32,
                    is_focusable: false,
                }
            })
            .collect()
    }

    #[test]
    fn reverse_scan_matches_linear_reference() {
        for (seed, layers) in [(1, 1), (7, 3), (99, 8), (12345, 2)] {
            let bs = boxes(400, layers, seed);
            for py in (0..700).step_by(23) {
                for px in (0..1000).step_by(29) {
                    let p = LogicalPoint::new(px as f32, py as f32);
                    let a = InteractionManager::hit_test(&bs, p).map(|h| h as *const _);
                    let b = hit_test_linear(&bs, p).map(|h| h as *const _);
                    assert_eq!(a, b, "seed {seed} ponto {px},{py}");
                    let first = InteractionManager::hits_at(&bs, p, 1)
                        .first()
                        .map(|h| *h as *const _);
                    assert_eq!(a, first);
                }
            }
        }
    }

    /// Interleaved micro-benchmark: `cargo test -p iron-engine-core --release --lib
    /// hit_test_bench -- --ignored --nocapture`. Prints the samples (ns per
    /// query) before/after for `iron-bench`'s `stats::change`.
    #[test]
    #[ignore]
    fn hit_test_bench() {
        use crate::time::Instant;
        for (label, n, layers) in [
            ("2000 caixas, 1 camada", 2000, 1),
            ("2000 caixas, 4 camadas", 2000, 4),
        ] {
            let bs = boxes(n, layers, 42);
            let pts: Vec<LogicalPoint> = (0..64)
                .map(|i| LogicalPoint::new((i * 37 % 1000) as f32, (i * 53 % 700) as f32))
                .collect();
            let (mut before, mut after) = (Vec::new(), Vec::new());
            for _ in 0..41 {
                let t = Instant::now();
                for p in &pts {
                    std::hint::black_box(hit_test_linear(&bs, *p));
                }
                before.push(t.elapsed().as_nanos() as f64 / pts.len() as f64);
                let t = Instant::now();
                for p in &pts {
                    std::hint::black_box(InteractionManager::hit_test(&bs, *p));
                }
                after.push(t.elapsed().as_nanos() as f64 / pts.len() as f64);
            }
            println!("BENCH {label}\nBEFORE {before:?}\nAFTER {after:?}");
        }
    }

    /// A 32 dp button (Compact density) receives a touch 6 dp
    /// from its edge, which falls on the background; with a mouse, the background stays the target.
    #[test]
    fn touch_grows_small_focusable_targets_to_48dp() {
        let bg = WidgetHitBox {
            geometry: None,
            id: WidgetId(1),
            rect: rect(0.0, 0.0, 400.0, 400.0),
            clip: rect(0.0, 0.0, 400.0, 400.0),
            z_layer: 0,
            is_focusable: false,
        };
        let button = WidgetHitBox {
            id: WidgetId(2),
            rect: rect(100.0, 100.0, 32.0, 32.0),
            is_focusable: true,
            ..bg.clone()
        };
        let boxes = [bg, button];
        // Right edge at 132; the centered 48 dp go from 92 to 140.
        let near = LogicalPoint::new(138.0, 116.0);
        let far = LogicalPoint::new(141.0, 116.0);
        let mut im = InteractionManager::new();
        assert_eq!(
            im.pointer_hit(&boxes, near).map(|h| h.id),
            Some(WidgetId(1))
        );
        im.touch_input = true;
        assert_eq!(
            im.pointer_hit(&boxes, near).map(|h| h.id),
            Some(WidgetId(2))
        );
        assert_eq!(im.pointer_hit(&boxes, far).map(|h| h.id), Some(WidgetId(1)));
        let inside = LogicalPoint::new(110.0, 110.0);
        assert_eq!(
            im.pointer_hit(&boxes, inside).map(|h| h.id),
            Some(WidgetId(2))
        );
    }

    /// A focusable container under the target (the page's scroll
    /// area, a clickable card) does not take the grown area from it; a
    /// neighbour's own drawing still does.
    #[test]
    fn touch_growth_beats_a_focusable_container_but_not_a_neighbour() {
        let scroll = WidgetHitBox {
            geometry: None,
            id: WidgetId(1),
            rect: rect(0.0, 0.0, 400.0, 400.0),
            clip: rect(0.0, 0.0, 400.0, 400.0),
            z_layer: 0,
            is_focusable: true,
        };
        let button = WidgetHitBox {
            id: WidgetId(2),
            rect: rect(100.0, 100.0, 40.0, 40.0),
            ..scroll.clone()
        };
        let neighbour = WidgetHitBox {
            id: WidgetId(3),
            rect: rect(142.0, 100.0, 40.0, 40.0),
            ..scroll.clone()
        };
        let boxes = [scroll, button, neighbour];
        let mut im = InteractionManager::new();
        im.touch_input = true;
        // 3 dp above the button: in its 48 dp area, over the scroll area.
        let above = LogicalPoint::new(120.0, 97.0);
        assert_eq!(
            im.pointer_hit(&boxes, above).map(|h| h.id),
            Some(WidgetId(2))
        );
        // On the neighbour's drawing, 2 dp from the button: the neighbour.
        let on_neighbour = LogicalPoint::new(143.0, 120.0);
        assert_eq!(
            im.pointer_hit(&boxes, on_neighbour).map(|h| h.id),
            Some(WidgetId(3))
        );
        // Far from both: the scroll area.
        let far = LogicalPoint::new(300.0, 300.0);
        assert_eq!(im.pointer_hit(&boxes, far).map(|h| h.id), Some(WidgetId(1)));
    }
}
