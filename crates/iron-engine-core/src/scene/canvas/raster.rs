//! CPU rasterization of the `Canvas2D`: fill, stroke and edge accumulation.
#![allow(clippy::indexing_slicing)]

use super::*;

impl Canvas2D {
    /// Filled rectangle (dp).
    pub fn fill_rect(&mut self, rect: LayoutRect, color: CanvasColor) {
        if let Some(rec) = self.rec.as_deref_mut() {
            if color.a > 0 {
                rec.push(VectorItem::Rects {
                    rects: vec![RectInstance {
                        rect,
                        color,
                        radius: 0.0,
                    }],
                });
                self.stats.fills += 1;
            }
            return;
        }
        // An axis-aligned rectangle's coverage is known per pixel
        // (the overlap of the pixel with it, `cx · cy`); it went through the
        // edge accumulator of a general path, which a heatmap of 25,600
        // cells paid for in every one of its pixels.
        if self.fill_rect_exact(rect, color) {
            return;
        }
        // Reused path (thousands of rectangles per raster without allocating).
        let mut p = std::mem::take(&mut self.scratch);
        p.clear();
        p.rect(rect);
        self.fill_path(&p, color);
        self.scratch = p;
    }

    /// `rect` (dp) filled with its exact per-pixel coverage, as the
    /// edge accumulator computes it for the same rectangle, with the same
    /// blending, mask and clip. `false` (nothing drawn) for a rectangle that
    /// is not finite, so the path takes it.
    fn fill_rect_exact(&mut self, rect: LayoutRect, color: CanvasColor) -> bool {
        let s = self.scale;
        let (x0, y0) = (rect.x * s, rect.y * s);
        let (x1, y1) = ((rect.x + rect.width) * s, (rect.y + rect.height) * s);
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return false;
        }
        self.stats.fills += 1;
        if color.a == 0 || x1 <= x0 || y1 <= y0 {
            return true;
        }
        let area = PxRect {
            x0: x0.floor().max(-1.0e6) as i32,
            y0: y0.floor().max(-1.0e6) as i32,
            x1: x1.ceil().min(1.0e6) as i32,
            y1: y1.ceil().min(1.0e6) as i32,
        }
        .intersect(self.clip)
        .intersect(self.full());
        if area.is_empty() {
            return true;
        }
        let src = premul(color, 1.0);
        let srcf = src.map(f32::from);
        let opaque = src[3] == 255;
        let w = self.width as usize;
        let mask = self.mask.as_deref();
        let span =
            |lo: f32, hi: f32, p: i32| (hi.min(p as f32 + 1.0) - lo.max(p as f32)).clamp(0.0, 1.0);
        // An opaque rectangle with no mask, the common case (every
        // cell of a heatmap): the coverage of its columns is known once,
        // whole rows take the colour as a run, and a row cut by the top or
        // the bottom edge blends one constant coverage, with the edge
        // columns on top. The general loop below re-measured each pixel.
        if opaque && mask.is_none() {
            let (cols, inner) = edge_columns(x0, x1, area.x0, area.x1);
            for y in area.y0..area.y1 {
                let cy = span(y0, y1, y);
                let Some(line) = self
                    .pixels
                    .get_mut(y as usize * w * 4..(y as usize + 1) * w * 4)
                else {
                    continue;
                };
                let line = line.as_chunks_mut::<4>().0;
                if let Some(run) = line.get_mut(inner.0 as usize..inner.1 as usize) {
                    if cy >= 1.0 {
                        run.fill(src);
                    } else if cy > 1.0 / 512.0 {
                        blend_run(run, srcf, cy);
                    }
                }
                for &(x, cx) in cols.iter().flatten() {
                    let cov = cx * cy;
                    if cov <= 1.0 / 512.0 {
                        continue;
                    }
                    if let Some(px) = line.get_mut(x as usize..x as usize + 1) {
                        if cov >= 1.0 {
                            px.fill(src);
                        } else {
                            blend_run(px, srcf, cov);
                        }
                    }
                }
            }
            return true;
        }
        for y in area.y0..area.y1 {
            let cy = span(y0, y1, y);
            let Some(line) = self
                .pixels
                .get_mut(y as usize * w * 4..(y as usize + 1) * w * 4)
            else {
                continue;
            };
            let line = line.as_chunks_mut::<4>().0;
            // The pixels fully inside an opaque rectangle, with no mask,
            // take its colour as a run (most of a heatmap cell's pixels).
            let (mut from, mut to) = (area.x0, area.x0);
            if opaque && mask.is_none() && cy >= 1.0 {
                from = (x0.ceil() as i32).clamp(area.x0, area.x1);
                to = (x1.floor() as i32).clamp(from, area.x1);
                if let Some(run) = line.get_mut(from as usize..to as usize) {
                    run.fill(src);
                }
            }
            for x in (area.x0..from).chain(to..area.x1) {
                let mut cov = span(x0, x1, x) * cy;
                if cov <= 1.0 / 512.0 {
                    continue;
                }
                if let Some(m) = mask {
                    let m = m.get(y as usize * w + x as usize).copied().unwrap_or(0);
                    if m == 0 {
                        continue;
                    }
                    if m < 255 {
                        cov *= f32::from(m) / 255.0;
                    }
                }
                let Some(dst) = line.get_mut(x as usize) else {
                    continue;
                };
                if opaque && cov >= 1.0 {
                    *dst = src;
                    continue;
                }
                let inv = 1.0 - srcf[3] * cov / 255.0;
                *dst = round4([
                    srcf[0] * cov + f32::from(dst[0]) * inv,
                    srcf[1] * cov + f32::from(dst[1]) * inv,
                    srcf[2] * cov + f32::from(dst[2]) * inv,
                    srcf[3] * cov + f32::from(dst[3]) * inv,
                ]);
            }
        }
        true
    }

    /// Fills `path` (all contours closed; overlaps with the same orientation
    /// saturate, with opposite orientation they cancel out).
    pub fn fill_path(&mut self, path: &Path2D, color: CanvasColor) {
        if path.is_empty() || color.a == 0 {
            return;
        }
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.push(VectorItem::Fill {
                path: path.clone(),
                paint: VectorPaint::Solid(color),
            });
            self.stats.fills += 1;
            return;
        }
        self.edges.clear();
        let s = self.scale;
        for contour in path.contours() {
            let n = contour.len();
            if n < 2 {
                continue;
            }
            for i in 0..n {
                let (a, b) = (contour[i], contour[(i + 1) % n]);
                self.edges.push([(a.0 * s, a.1 * s), (b.0 * s, b.1 * s)]);
            }
        }
        self.stats.fills += 1;
        self.rasterize(color);
    }

    /// Filled circle with center `(cx, cy)` and radius `r` (dp).
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: CanvasColor) {
        if !(r.is_finite() && r > 0.0) {
            return;
        }
        if let Some(rec) = self.rec.as_deref_mut() {
            // Recorded as a point: the radius does not scale with the transform.
            if color.a > 0 && cx.is_finite() && cy.is_finite() {
                rec.push(VectorItem::Points {
                    shape: PointShape::Circle,
                    points: vec![PointInstance {
                        x: cx,
                        y: cy,
                        radius: r,
                        color,
                    }],
                });
                self.stats.fills += 1;
            }
            return;
        }
        let mut p = Path2D::new();
        p.arc(cx, cy, r, 0.0, std::f32::consts::TAU);
        self.fill_path(&p, color);
    }

    /// Line from `a` to `b` with a stroke of `width` dp (square caps).
    pub fn stroke_line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: CanvasColor) {
        if let Some(rec) = self.rec.as_deref_mut() {
            let finite = a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite();
            if finite && color.a > 0 && width.is_finite() && width > 0.0 {
                rec.push(VectorItem::Segments {
                    width,
                    cap: LineCap::Square,
                    segments: vec![SegmentInstance { a, b, color }],
                });
                self.stats.segments += 1;
            }
            return;
        }
        self.stroke_polyline(&[a, b], width, color);
    }

    /// Polyline with a stroke of `width` dp in a single rasterization pass.
    /// Each segment becomes a quadrilateral with square caps (half the width
    /// beyond each vertex), which closes the joins; non-finite points
    /// break the line.
    pub fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: CanvasColor) {
        if points.len() < 2 || color.a == 0 || !(width.is_finite() && width > 0.0) {
            return;
        }
        if let Some(rec) = self.rec.as_deref_mut() {
            let mut path = Path2D::new();
            let mut segments = 0usize;
            let mut pen = false;
            for p in points {
                if !(p.0.is_finite() && p.1.is_finite()) {
                    pen = false;
                    continue;
                }
                if pen {
                    path.line_to(p.0, p.1);
                    segments += 1;
                } else {
                    path.move_to(p.0, p.1);
                }
                pen = true;
            }
            if segments > 0 {
                rec.push(VectorItem::Stroke {
                    path,
                    style: StrokeStyle::legacy(width),
                    paint: VectorPaint::Solid(color),
                });
                self.stats.segments += segments;
            }
            return;
        }
        self.edges.clear();
        let s = self.scale;
        let hw = (width * s * 0.5).max(0.5);
        let mut segments = 0usize;
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
                continue;
            }
            let (ax, ay, bx, by) = (a.0 * s, a.1 * s, b.0 * s, b.1 * s);
            let (dx, dy) = (bx - ax, by - ay);
            let len = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = if len > 1e-6 {
                (dx / len, dy / len)
            } else {
                (1.0, 0.0)
            };
            // Half-width extension at the ends and normal on the left.
            let (ex, ey) = (ux * hw, uy * hw);
            let (nx, ny) = (-uy * hw, ux * hw);
            let p0 = (ax - ex + nx, ay - ey + ny);
            let p1 = (bx + ex + nx, by + ey + ny);
            let p2 = (bx + ex - nx, by + ey - ny);
            let p3 = (ax - ex - nx, ay - ey - ny);
            self.edges.push([p0, p1]);
            self.edges.push([p1, p2]);
            self.edges.push([p2, p3]);
            self.edges.push([p3, p0]);
            segments += 1;
        }
        self.stats.segments += segments;
        self.rasterize(color);
    }

    /// Fills `path` ("non-zero") with `paint` (solid or gradient).
    pub fn fill_path_paint(&mut self, path: &Path2D, paint: &VectorPaint) {
        if path.is_empty() || !paint.is_visible() {
            return;
        }
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.push(if self.even_odd {
                VectorItem::FillEvenOdd {
                    path: path.clone(),
                    paint: paint.clone(),
                }
            } else {
                VectorItem::Fill {
                    path: path.clone(),
                    paint: paint.clone(),
                }
            });
            self.stats.fills += 1;
            return;
        }
        if let VectorPaint::Solid(c) = paint {
            if !self.even_odd {
                self.fill_path(path, *c);
                return;
            }
        }
        self.edges.clear();
        let s = self.scale;
        for contour in path.contours() {
            let n = contour.len();
            for i in 0..n {
                let (a, b) = (contour[i], contour[(i + 1) % n]);
                self.edges.push([(a.0 * s, a.1 * s), (b.0 * s, b.1 * s)]);
            }
        }
        self.stats.fills += 1;
        match paint {
            VectorPaint::Solid(c) => self.rasterize(*c),
            _ => self.rasterize_paint(CanvasColor::TRANSPARENT, Some(paint)),
        }
    }

    /// Stroke of `path` with the joins, caps and dash of `style` and
    /// `paint`. On the CPU the coverage is the distance to the whole stroke (union
    /// by maximum), without the sum at the joins of [`Canvas2D::stroke_polyline`]
    /// (which darkened small dots on smooth curves); these are the same formulas
    /// as the GPU shader ([`crate::scene::vector::sdf`]).
    pub fn stroke_path(&mut self, path: &Path2D, style: &StrokeStyle, paint: &VectorPaint) {
        if path.len() < 2 || !paint.is_visible() || style.half_width_px(1.0) <= 0.0 {
            return;
        }
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.push(VectorItem::Stroke {
                path: path.clone(),
                style: style.clone(),
                paint: paint.clone(),
            });
            self.stats.segments += path.len().saturating_sub(1);
            return;
        }
        let runs = stroke_runs(path);
        let hw = style.half_width_px(self.scale);
        let segments: usize = runs.iter().map(|r| r.len().saturating_sub(3)).sum();
        self.stats.segments += segments;
        self.stroke_runs_cpu(&runs, style, hw, paint);
    }

    fn stroke_runs_cpu(
        &mut self,
        runs: &[Vec<StrokeVertex>],
        style: &StrokeStyle,
        hw: f32,
        paint: &VectorPaint,
    ) {
        let s = self.scale;
        let (cap, join, limit) = (style.cap.code(), style.join.code(), style.miter());
        let dash = style.dash_pattern();
        let ext = if join == 0 {
            hw * limit.max(1.5)
        } else {
            hw * 1.5
        } + 2.0;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for v in runs.iter().flatten() {
            x0 = x0.min(v[0] * s);
            y0 = y0.min(v[1] * s);
            x1 = x1.max(v[0] * s);
            y1 = y1.max(v[1] * s);
        }
        if x0 > x1 {
            return;
        }
        let area = PxRect {
            x0: (x0 - ext).floor().max(-1.0e6) as i32,
            y0: (y0 - ext).floor().max(-1.0e6) as i32,
            x1: (x1 + ext).ceil().min(1.0e6) as i32,
            y1: (y1 + ext).ceil().min(1.0e6) as i32,
        }
        .intersect(self.clip)
        .intersect(self.full());
        if area.is_empty() {
            return;
        }
        let aw = (area.x1 - area.x0) as usize;
        let need = aw * (area.y1 - area.y0) as usize;
        if self.cov.len() < need {
            self.cov.resize(need, 0.0);
        }
        let px = |v: &StrokeVertex| [v[0] * s, v[1] * s];
        let body_ext = hw * 1.5 + 2.0;
        for run in runs {
            for i in 0..run.len().saturating_sub(3) {
                let (z, a, b, n) = (
                    px(&run[i]),
                    px(&run[i + 1]),
                    px(&run[i + 2]),
                    px(&run[i + 3]),
                );
                let (sa, sb) = (run[i + 1][2], run[i + 2][2]);
                let degenerate = |p: [f32; 2], q: [f32; 2]| {
                    (p[0] - q[0]).abs() < 1e-4 && (p[1] - q[1]).abs() < 1e-4
                };
                let start_cap = degenerate(z, a);
                let end_cap = degenerate(b, n);
                let with_join =
                    !start_cap && dash.as_ref().is_none_or(|d| sdf::dash_gap(sa, d) <= 0.0);
                // Everything that does not depend on the pixel is computed
                // once per segment. The body of the stroke, its caps
                // and a round or bevel join reach `hw * 1.5` (plus the
                // anti-aliasing) from the segment's box; only the tip of a
                // miter reaches further, and it gets its own box below.
                let shape = sdf::SegmentShape::new(
                    a,
                    b,
                    sa,
                    sb,
                    hw,
                    cap,
                    start_cap,
                    end_cap,
                    dash.as_ref(),
                );
                let join_shape = with_join.then(|| sdf::JoinShape::new(z, a, b, hw, join, limit));
                let seg = PxRect {
                    x0: (a[0].min(b[0]) - body_ext).floor() as i32,
                    y0: (a[1].min(b[1]) - body_ext).floor() as i32,
                    x1: (a[0].max(b[0]) + body_ext).ceil() as i32,
                    y1: (a[1].max(b[1]) + body_ext).ceil() as i32,
                }
                .intersect(area);
                if !seg.is_empty() {
                    for y in seg.y0..seg.y1 {
                        let row = (y - area.y0) as usize * aw;
                        for x in seg.x0..seg.x1 {
                            let p = [x as f32 + 0.5, y as f32 + 0.5];
                            let mut d = shape.distance(p);
                            if let Some(j) = &join_shape {
                                d = d.min(j.distance(p));
                            }
                            let c = sdf::coverage(d);
                            let cell = &mut self.cov[row + (x - area.x0) as usize];
                            if c > *cell {
                                *cell = c;
                            }
                        }
                    }
                }
                // A miter tip reaches `hw * limit` from the vertex, further than
                // the body box: the join term is also evaluated in a box around
                // the vertex, as far as the join reaches (its coverage is zero
                // beyond `reach + 0.5`).
                if let Some(j) = &join_shape {
                    let r = j.reach() + 1.0;
                    if r > body_ext {
                        let tip = PxRect {
                            x0: (a[0] - r).floor() as i32,
                            y0: (a[1] - r).floor() as i32,
                            x1: (a[0] + r).ceil() as i32,
                            y1: (a[1] + r).ceil() as i32,
                        }
                        .intersect(area);
                        for y in tip.y0..tip.y1 {
                            let row = (y - area.y0) as usize * aw;
                            let inside_rows = y >= seg.y0 && y < seg.y1 && !seg.is_empty();
                            let mut x = tip.x0;
                            while x < tip.x1 {
                                if inside_rows && x >= seg.x0 && x < seg.x1 {
                                    // The body box was done with the segment term.
                                    x = seg.x1;
                                    continue;
                                }
                                let c = sdf::coverage(j.distance([x as f32 + 0.5, y as f32 + 0.5]));
                                let cell = &mut self.cov[row + (x - area.x0) as usize];
                                if c > *cell {
                                    *cell = c;
                                }
                                x += 1;
                            }
                        }
                    }
                }
            }
        }
        let solid = match paint {
            VectorPaint::Solid(c) => Some(premul(*c, 1.0).map(f32::from)),
            _ => None,
        };
        let stops = paint.stops();
        for y in area.y0..area.y1 {
            let row = (y - area.y0) as usize * aw;
            for x in area.x0..area.x1 {
                let cell = &mut self.cov[row + (x - area.x0) as usize];
                let c = std::mem::take(cell);
                if c > 1.0 / 512.0 {
                    let src = solid.unwrap_or_else(|| Self::paint_px(paint, &stops, s, x, y));
                    self.blend_at(x, y, src, c);
                }
            }
        }
    }

    /// Premultiplied color (0..=255) of `paint` at the center of pixel `(x, y)`.
    fn paint_px(paint: &VectorPaint, stops: &[GradientStop], s: f32, x: i32, y: i32) -> [f32; 4] {
        let c = gradient_at(
            stops,
            paint.gradient_t((x as f32 + 0.5) / s, (y as f32 + 0.5) / s),
        );
        let a = c[3] / 255.0;
        [c[0] * a, c[1] * a, c[2] * a, c[3]].map(|v| v.round())
    }

    /// Blends `src` (premultiplied) with coverage `cov` into the pixel,
    /// respecting the path-clip mask.
    #[inline]
    pub(super) fn blend_at(&mut self, x: i32, y: i32, src: [f32; 4], cov: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let i = y as usize * self.width as usize + x as usize;
        let mut cov = cov;
        if let Some(mask) = &self.mask {
            let m = mask.get(i).copied().unwrap_or(0);
            if m == 0 {
                return;
            }
            if m < 255 {
                cov *= f32::from(m) / 255.0;
            }
        }
        if let Some(dst) = self.pixels.get_mut(i * 4..i * 4 + 4) {
            blend(dst, src, cov);
        }
    }

    /// Draws the distance shape `sdf` (pixels) in the box `bbox` (pixels).
    fn draw_sdf(&mut self, bbox: [f32; 4], src: [f32; 4], d: impl Fn([f32; 2]) -> f32) {
        let r = PxRect {
            x0: bbox[0].floor().max(-1.0e6) as i32,
            y0: bbox[1].floor().max(-1.0e6) as i32,
            x1: bbox[2].ceil().min(1.0e6) as i32,
            y1: bbox[3].ceil().min(1.0e6) as i32,
        }
        .intersect(self.clip)
        .intersect(self.full());
        if r.is_empty() {
            return;
        }
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let c = sdf::coverage(d([x as f32 + 0.5, y as f32 + 0.5]));
                if c > 1.0 / 512.0 {
                    self.blend_at(x, y, src, c);
                }
            }
        }
    }

    /// Instanced points (radius in dp; on the GPU it does not scale with the
    /// command's transform).
    pub fn fill_points(&mut self, shape: PointShape, points: &[PointInstance]) {
        if let Some(rec) = self.rec.as_deref_mut() {
            if !points.is_empty() {
                rec.push(VectorItem::Points {
                    shape,
                    points: points.to_vec(),
                });
                self.stats.fills += points.len();
            }
            return;
        }
        let s = self.scale;
        let code = shape.code();
        for p in points {
            if !(p.x.is_finite() && p.y.is_finite() && p.radius.is_finite()) || p.color.a == 0 {
                continue;
            }
            let (c, r) = ([p.x * s, p.y * s], p.radius * s);
            let src = premul(p.color, 1.0).map(f32::from);
            self.draw_sdf(
                [
                    c[0] - r - 1.0,
                    c[1] - r - 1.0,
                    c[0] + r + 1.0,
                    c[1] + r + 1.0,
                ],
                src,
                |q| sdf::point(q, c, r, code),
            );
            self.stats.fills += 1;
        }
    }

    /// Instanced rectangles (corners with local radius).
    pub fn fill_rects(&mut self, rects: &[RectInstance]) {
        if let Some(rec) = self.rec.as_deref_mut() {
            if !rects.is_empty() {
                rec.push(VectorItem::Rects {
                    rects: rects.to_vec(),
                });
                self.stats.fills += rects.len();
            }
            return;
        }
        let s = self.scale;
        for r in rects {
            let v = r.rect.to_array().map(|v| v * s);
            if !v.iter().all(|v| v.is_finite()) || r.color.a == 0 || v[2] <= 0.0 || v[3] <= 0.0 {
                continue;
            }
            let radius = if r.radius.is_finite() {
                r.radius * s
            } else {
                0.0
            };
            let src = premul(r.color, 1.0).map(f32::from);
            self.draw_sdf(
                [v[0] - 1.0, v[1] - 1.0, v[0] + v[2] + 1.0, v[1] + v[3] + 1.0],
                src,
                |q| sdf::rounded_rect(q, v, radius),
            );
            self.stats.fills += 1;
        }
    }

    /// Triangles with a color at each corner (three vertices each).
    pub fn fill_mesh(&mut self, vertices: &[MeshVertex]) {
        if let Some(rec) = self.rec.as_deref_mut() {
            if !vertices.is_empty() {
                rec.push(VectorItem::Mesh {
                    vertices: vertices.to_vec(),
                });
                self.stats.fills += 1;
            }
            return;
        }
        let s = self.scale;
        for &[a, b, c] in vertices.as_chunks::<3>().0 {
            let at = |v: MeshVertex| [v.x * s, v.y * s];
            // Twice the area on the side of `p` of the edge from `a` to `b`.
            let side = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
                (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
            };
            let (b, c) = if side(at(a), at(b), at(c)) < 0.0 {
                (c, b)
            } else {
                (b, c)
            };
            let [pa, pb, pc] = [a, b, c].map(at);
            let area = side(pa, pb, pc);
            if !area.is_finite() || area <= 0.0 {
                continue;
            }
            // A pixel on an edge two triangles share belongs to one of them.
            let inside = |v: f32, a: [f32; 2], b: [f32; 2]| {
                v > 0.0 || (v == 0.0 && (a[1] > b[1] || (a[1] == b[1] && a[0] < b[0])))
            };
            let low = |i: usize| pa[i].min(pb[i]).min(pc[i]).floor().max(-1.0e6) as i32;
            let high = |i: usize| pa[i].max(pb[i]).max(pc[i]).ceil().min(1.0e6) as i32;
            let area_px = PxRect {
                x0: low(0),
                y0: low(1),
                x1: high(0),
                y1: high(1),
            }
            .intersect(self.clip)
            .intersect(self.full());
            let colors =
                [a, b, c].map(|v| [v.color.r, v.color.g, v.color.b, v.color.a].map(f32::from));
            for y in area_px.y0..area_px.y1 {
                for x in area_px.x0..area_px.x1 {
                    let p = [x as f32 + 0.5, y as f32 + 0.5];
                    let w = [side(pb, pc, p), side(pc, pa, p), side(pa, pb, p)];
                    if inside(w[0], pb, pc) && inside(w[1], pc, pa) && inside(w[2], pa, pb) {
                        let mix = |i: usize| {
                            (colors[0][i] * w[0] + colors[1][i] * w[1] + colors[2][i] * w[2]) / area
                        };
                        let alpha = mix(3);
                        let src = [0, 1, 2].map(|i| mix(i) * alpha / 255.0);
                        self.blend_at(x, y, [src[0], src[1], src[2], alpha], 1.0);
                    }
                }
            }
        }
        self.stats.fills += 1;
    }

    /// Independent segments of `width` dp with cap `cap`.
    pub fn stroke_segments(&mut self, width: f32, cap: LineCap, segments: &[SegmentInstance]) {
        if !(width.is_finite() && width > 0.0) {
            return;
        }
        if let Some(rec) = self.rec.as_deref_mut() {
            if !segments.is_empty() {
                rec.push(VectorItem::Segments {
                    width,
                    cap,
                    segments: segments.to_vec(),
                });
                self.stats.segments += segments.len();
            }
            return;
        }
        let s = self.scale;
        let hw = StrokeStyle::new(width).half_width_px(s);
        let code = cap.code();
        for g in segments {
            let (a, b) = ([g.a.0 * s, g.a.1 * s], [g.b.0 * s, g.b.1 * s]);
            if !(a.iter().chain(b.iter()).all(|v| v.is_finite())) || g.color.a == 0 {
                continue;
            }
            let e = hw * 1.5 + 1.0;
            let src = premul(g.color, 1.0).map(f32::from);
            self.draw_sdf(
                [
                    a[0].min(b[0]) - e,
                    a[1].min(b[1]) - e,
                    a[0].max(b[0]) + e,
                    a[1].max(b[1]) + e,
                ],
                src,
                |q| sdf::segment(q, a, b, 0.0, 0.0, hw, code, true, true, None),
            );
            self.stats.segments += 1;
        }
    }

    /// Rasterizes `self.edges` (pixels) with `color`.
    fn rasterize(&mut self, color: CanvasColor) {
        self.rasterize_paint(color, None);
    }

    /// Like [`Canvas2D::rasterize`]; with `gradient`, the color comes from the gradient
    /// at the center of each pixel. The path-clip mask applies to both.
    fn rasterize_paint(&mut self, color: CanvasColor, gradient: Option<&VectorPaint>) {
        if self.edges.is_empty() {
            return;
        }
        let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for [a, b] in &self.edges {
            for p in [a, b] {
                if p.0.is_finite() && p.1.is_finite() {
                    minx = minx.min(p.0);
                    maxx = maxx.max(p.0);
                    miny = miny.min(p.1);
                    maxy = maxy.max(p.1);
                }
            }
        }
        if minx > maxx {
            return;
        }
        let bbox = PxRect {
            x0: minx.floor().max(-1.0e6) as i32,
            y0: miny.floor().max(-1.0e6) as i32,
            x1: maxx.ceil().min(1.0e6) as i32 + 1,
            y1: maxy.ceil().min(1.0e6) as i32 + 1,
        };
        let area = bbox.intersect(self.clip).intersect(self.full());
        if area.is_empty() {
            return;
        }
        let (cx0, cx1) = (area.x0 as f32, area.x1 as f32);
        // Area accumulator (`stride` = width + 2), starting at its corner.
        let stride = (area.x1 - area.x0) as usize + 2;
        let need = stride * (area.y1 - area.y0) as usize;
        if self.acc.len() < need {
            self.acc.resize(need, 0.0);
        }
        let edges = std::mem::take(&mut self.edges);
        for [a, b] in &edges {
            edge_rows(area, cx0, cx1, *a, *b, |r| {
                if let Some(span) = self.spans.get_mut(r.y as usize) {
                    span.0 = span.0.min(r.x0i);
                    span.1 = span.1.max(r.last());
                }
                let row = (r.y - area.y0) as usize * stride;
                add_row(&mut self.acc, &r, |i| row + (i - area.x0) as usize);
            });
        }
        self.edges = edges;
        let src = premul(color, 1.0);
        let srcf = src.map(f32::from);
        let w = self.width as usize;
        let opaque = src[3] == 255;
        // Terms of `blend` for the last coverage (constant between edges):
        // the same operations, computed once per span.
        let (mut last, mut pre, mut inv) = (-1.0f32, [0.0f32; 4], 0.0f32);
        let mask = self.mask.as_deref();
        let stops = gradient.map(VectorPaint::stops).unwrap_or_default();
        let scale = self.scale;
        let even_odd = self.even_odd;
        let mut put = |dst: &mut [u8; 4], cov: f32, x: usize, y: usize| {
            let mut cov = cov;
            if let Some(m) = mask {
                let m = m.get(y * w + x).copied().unwrap_or(0);
                if m == 0 {
                    return;
                }
                if m < 255 {
                    cov *= f32::from(m) / 255.0;
                }
            }
            if let Some(paint) = gradient {
                let src = Self::paint_px(paint, &stops, scale, x as i32, y as i32);
                let inv = 1.0 - src[3] * cov / 255.0;
                *dst = round4([0, 1, 2, 3].map(|k| src[k] * cov + f32::from(dst[k]) * inv));
                return;
            }
            if opaque && cov >= 1.0 {
                // Opaque and covered: `blend` would give the color itself.
                *dst = src;
                return;
            }
            if cov != last {
                last = cov;
                inv = 1.0 - srcf[3] * cov / 255.0;
                pre = srcf.map(|s| s * cov);
            }
            *dst = round4([
                pre[0] + f32::from(dst[0]) * inv,
                pre[1] + f32::from(dst[1]) * inv,
                pre[2] + f32::from(dst[2]) * inv,
                pre[3] + f32::from(dst[3]) * inv,
            ]);
        };
        for y in area.y0..area.y1 {
            let (lo, hi) = std::mem::replace(&mut self.spans[y as usize], EMPTY_SPAN);
            if lo > hi {
                // No edge on the row: zero coverage.
                continue;
            }
            let row = (y - area.y0) as usize * stride;
            let Some(line) = self
                .pixels
                .get_mut(y as usize * w * 4..(y as usize + 1) * w * 4)
            else {
                continue;
            };
            let line = line.as_chunks_mut::<4>().0;
            // Before `lo` the sum is zero; the cells of the span are read and
            // zeroed; after `hi` the sum no longer changes.
            let mut sum = 0.0f32;
            // Span cells (those with `x ≥ x1` only enter the sum and are zeroed).
            let start = row + (lo - area.x0) as usize;
            let cells = &mut self.acc[start..=start + (hi - lo) as usize];
            let shown = ((area.x1.min(hi + 1) - lo).max(0) as usize)
                .min(cells.len())
                .min(line.len().saturating_sub(lo as usize));
            let (visible, rest) = cells.split_at_mut(shown);
            let pix = line
                .get_mut(lo as usize..lo as usize + shown)
                .unwrap_or_default();
            let yu = y as usize;
            for (i, (cell, dst)) in visible.iter_mut().zip(pix).enumerate() {
                sum += *cell;
                *cell = 0.0;
                let cov = fold(sum, even_odd);
                if cov > 1.0 / 512.0 {
                    put(dst, cov, lo as usize + i, yu);
                }
            }
            for cell in rest {
                sum += *cell;
                *cell = 0.0;
            }
            let cov = fold(sum, even_odd);
            if cov > 1.0 / 512.0 && hi + 1 < area.x1 {
                if let Some(run) = line.get_mut((hi + 1) as usize..area.x1 as usize) {
                    for (i, dst) in run.iter_mut().enumerate() {
                        put(dst, cov, (hi + 1) as usize + i, yu);
                    }
                }
            }
        }
    }
}

/// Coverage of the area sum: "non-zero" saturates at 1; even-odd folds the
/// Up to two partial columns of a rectangle: (pixel column, coverage).
type EdgeColumns = [Option<(i32, f32)>; 2];

/// The columns of `x0..x1` (device px) inside `lo..hi` that the rectangle
/// covers only in part, with their coverage, and the run `inner` it covers
/// whole. A rectangle inside one pixel has one partial column and no run.
fn edge_columns(x0: f32, x1: f32, lo: i32, hi: i32) -> (EdgeColumns, (i32, i32)) {
    let span = |p: i32| (x1.min(p as f32 + 1.0) - x0.max(p as f32)).clamp(0.0, 1.0);
    let first = (x0.ceil() as i32).clamp(lo, hi);
    let last = (x1.floor() as i32).clamp(first, hi);
    let left = (x0.floor() as i32).max(lo);
    let right = last;
    let mut cols = [None, None];
    if left < first {
        cols[0] = Some((left, span(left)));
    }
    if right < hi && (x1 > right as f32) && Some(right) != cols[0].map(|c| c.0) {
        cols[1] = Some((right, span(right)));
    }
    (cols, (first, last))
}

/// `dst = src·cov + dst·(1 − src.a·cov)` over a run of pixels with one
/// coverage (premultiplied `src` as floats), as the general loop blends each.
fn blend_run(run: &mut [[u8; 4]], srcf: [f32; 4], cov: f32) {
    let a = srcf.map(|c| c * cov);
    let inv = 1.0 - srcf[3] * cov / 255.0;
    for dst in run {
        *dst = round4([
            a[0] + f32::from(dst[0]) * inv,
            a[1] + f32::from(dst[1]) * inv,
            a[2] + f32::from(dst[2]) * inv,
            a[3] + f32::from(dst[3]) * inv,
        ]);
    }
}

/// sum in a sawtooth (1 within 1 turn, 0 within 2).
#[inline]
fn fold(sum: f32, even_odd: bool) -> f32 {
    let a = sum.abs();
    if even_odd {
        let m = a % 2.0;
        if m > 1.0 {
            2.0 - m
        } else {
            m
        }
    } else {
        a.min(1.0)
    }
}

pub(super) fn premul(c: CanvasColor, k: f32) -> [u8; 4] {
    let a = c.a as f32 / 255.0 * k;
    [
        (c.r as f32 * a).round() as u8,
        (c.g as f32 * a).round() as u8,
        (c.b as f32 * a).round() as u8,
        (a * 255.0).round() as u8,
    ]
}

/// `dst = src·k + dst·(1 − src.a·k)` (premultiplied, 0..=255).
#[inline]
pub(super) fn blend(dst: &mut [u8], src: [f32; 4], k: f32) {
    let inv = 1.0 - src[3] * k / 255.0;
    for c in 0..4 {
        let v = src[c] * k + dst[c] as f32 * inv;
        dst[c] = round_u8(v);
    }
}

/// `v.round().clamp(0.0, 255.0) as u8` without calling `roundf` (which, without
/// SSE4.1, is a library call per channel): truncates and adds 1 if the
/// fractional part (exact in f32 below 2²⁴) is ≥ 0.5.
#[inline]
pub(super) fn round4(v: [f32; 4]) -> [u8; 4] {
    // Same computation as `round_u8`, in four lanes (vectorizable).
    let v = v.map(|v| v.clamp(0.0, 256.0));
    let t = v.map(|v| v as i32);
    let f = [
        v[0] - t[0] as f32,
        v[1] - t[1] as f32,
        v[2] - t[2] as f32,
        v[3] - t[3] as f32,
    ];
    [
        (t[0] + i32::from(f[0] >= 0.5)).min(255) as u8,
        (t[1] + i32::from(f[1] >= 0.5)).min(255) as u8,
        (t[2] + i32::from(f[2] >= 0.5)).min(255) as u8,
        (t[3] + i32::from(f[3] >= 0.5)).min(255) as u8,
    ]
}

#[inline]
pub(super) fn round_u8(v: f32) -> u8 {
    let v = v.clamp(0.0, 256.0);
    let t = v as u32;
    let r = t + u32::from(v - t as f32 >= 0.5);
    r.min(255) as u8
}

/// `v.floor() as i32` for finite `v ≥ 0` (truncating is already the floor).
#[inline]
fn floor_pos(v: f32) -> i32 {
    v as i32
}

/// `v.ceil() as i32` for finite `v ≥ 0`.
#[inline]
fn ceil_pos(v: f32) -> i32 {
    let t = v as i32;
    t + i32::from((t as f32) < v)
}

/// Empty span (no cell touched in the row).
pub(super) const EMPTY_SPAN: (i32, i32) = (i32::MAX, i32::MIN);

/// Portion of an edge within a pixel row.
#[derive(Debug, Clone, Copy)]
struct EdgeRow {
    y: i32,
    /// x of entry and exit in the row (sorted and limited to the clip).
    xa: f32,
    xb: f32,
    /// First and last cells touched.
    x0i: i32,
    x1i: i32,
    /// Signed height of the portion.
    d: f32,
}

impl EdgeRow {
    /// Last cell written by [`add_row`].
    fn last(&self) -> i32 {
        self.x1i.max(self.x0i + 1)
    }
}

/// Walks the rows of `area` crossed by the edge `p0 → p1`, with x
/// limited to `[cx0, cx1]` (whatever is to the left falls into the first column and
/// preserves the row sum).
#[inline]
fn edge_rows(
    area: PxRect,
    cx0: f32,
    cx1: f32,
    p0: (f32, f32),
    p1: (f32, f32),
    mut f: impl FnMut(EdgeRow),
) {
    if !(p0.0.is_finite() && p0.1.is_finite() && p1.0.is_finite() && p1.1.is_finite()) {
        return;
    }
    if p0.1 == p1.1 {
        return;
    }
    let (dir, p0, p1) = if p0.1 < p1.1 {
        (1.0f32, p0, p1)
    } else {
        (-1.0f32, p1, p0)
    };
    let ytop = p0.1.max(area.y0 as f32);
    let ybot = p1.1.min(area.y1 as f32);
    if ytop >= ybot {
        return;
    }
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0 + (ytop - p0.1) * dxdy;
    // `ytop`, `ybot`, `xa` and `xb` are ≥ 0 (inside the canvas): floor and ceiling
    // por truncamento.
    let yi0 = floor_pos(ytop);
    let yi1 = ceil_pos(ybot);
    for y in yi0..yi1 {
        let ya = (y as f32).max(ytop);
        let yb = ((y + 1) as f32).min(ybot);
        let dy = yb - ya;
        if dy <= 0.0 {
            continue;
        }
        let xnext = x + dxdy * dy;
        let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let xa = xa.clamp(cx0, cx1);
        let xb = xb.clamp(cx0, cx1);
        f(EdgeRow {
            y,
            xa,
            xb,
            x0i: floor_pos(xa),
            x1i: ceil_pos(xb),
            d: dy * dir,
        });
        x = xnext;
    }
}

/// Accumulates the signed area of a portion; `at(i)` is the index of cell `i`.
#[inline]
fn add_row(acc: &mut [f32], r: &EdgeRow, at: impl Fn(i32) -> usize) {
    let EdgeRow {
        xa,
        xb,
        x0i,
        x1i,
        d,
        ..
    } = *r;
    let x0floor = x0i as f32;
    let x1ceil = x1i as f32;
    if x1i <= x0i + 1 {
        let xmf = 0.5 * (xa + xb) - x0floor;
        acc[at(x0i)] += d - d * xmf;
        acc[at(x0i + 1)] += d * xmf;
    } else {
        let s = 1.0 / (xb - xa);
        let x0f = xa - x0floor;
        let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
        let x1f = xb - x1ceil + 1.0;
        let am = 0.5 * s * x1f * x1f;
        acc[at(x0i)] += d * a0;
        if x1i == x0i + 2 {
            acc[at(x0i + 1)] += d * (1.0 - a0 - am);
        } else {
            let a1 = s * (1.5 - x0f);
            acc[at(x0i + 1)] += d * (a1 - a0);
            for xi in x0i + 2..x1i - 1 {
                acc[at(xi)] += d * s;
            }
            let a2 = a1 + (x1i - x0i - 3) as f32 * s;
            acc[at(x1i - 1)] += d * (1.0 - a2 - am);
        }
        acc[at(x1i)] += d * am;
    }
}

/// The stroke rasterizer computes what is constant per segment once
/// and visits a tighter box around each segment. These tests keep the
/// previous implementation (its loop and its distance functions, with the same
/// rule for the cuts between segments)
/// as the reference and compare the pixels, exactly.
#[cfg(test)]
mod stroke_equivalence {
    use super::*;
    use crate::scene::vector::sdf;
    use crate::scene::LineJoin;

    /// Distance to the segment `a → b` (pixels) with half width `hw`.
    /// `sa`/`sb` are the local accumulated lengths of the ends (for the
    /// dash); `start_cap`/`end_cap` say whether the end is an end of the
    /// contour (internal ones are butt and the join covers the rest).
    #[allow(clippy::too_many_arguments)]
    pub fn ref_segment(
        p: [f32; 2],
        a: [f32; 2],
        b: [f32; 2],
        sa: f32,
        sb: f32,
        hw: f32,
        cap: u32,
        start_cap: bool,
        end_cap: bool,
        dash: Option<&crate::scene::vector::DashPattern>,
    ) -> f32 {
        let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
        let len = (abx * abx + aby * aby).sqrt();
        let (apx, apy) = (p[0] - a[0], p[1] - a[1]);
        if len < 1e-6 {
            if !(start_cap && end_cap) {
                return sdf::FAR;
            }
            return match cap {
                2 => (apx * apx + apy * apy).sqrt() - hw,
                1 => sdf::box2(apx.abs() - hw, apy.abs() - hw),
                _ => sdf::FAR,
            };
        }
        let (ux, uy) = (abx / len, aby / len);
        let t = apx * ux + apy * uy;
        let n = (ux * apy - uy * apx).abs();
        // Signed distances along (negative inside).
        let (mut e_end, mut capped_end) = (-sdf::FAR, false);
        for (e, cap) in [(t - len, end_cap), (-t, start_cap)] {
            if (cap || e > 0.01) && e > e_end {
                (e_end, capped_end) = (e, cap);
            }
        }
        let e_dash = match dash {
            Some(d) if (sb - sa).abs() > 1e-9 => {
                let k = (sb - sa) / len;
                let s = sa + t.clamp(0.0, len) * k;
                sdf::dash_gap(s, d) / k.abs()
            }
            _ => -sdf::FAR,
        };
        let (e, capped) = if e_dash > e_end {
            (e_dash, true)
        } else {
            (e_end, capped_end)
        };
        let y = n - hw;
        if !capped {
            return sdf::box2(e, y);
        }
        match cap {
            1 => sdf::box2(e - hw, y),
            2 => {
                if e > 0.0 {
                    (e * e + n * n).sqrt() - hw
                } else {
                    y
                }
            }
            _ => sdf::box2(e, y),
        }
    }

    /// The previous join distance bounded by the disk around the vertex
    /// (`pts[0]`) that holds the polygon, written independently of
    /// `JoinShape`.
    fn ref_clip(d: f32, p: [f32; 2], pts: &[[f32; 2]]) -> f32 {
        let a = pts[0];
        // Inside both cuts (the edges that touch `a`): only the others count.
        let d = if d < sdf::FAR {
            JoinEdges::of(pts).distance(p)
        } else {
            d
        };
        let radius = pts
            .iter()
            .map(|q| ((q[0] - a[0]).powi(2) + (q[1] - a[1]).powi(2)).sqrt())
            .fold(0.0f32, f32::max);
        d.max(((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt() - radius)
    }

    /// The edges of a join polygon, each as a point and its outward normal.
    struct JoinEdges(Vec<([f32; 2], [f32; 2])>);

    impl JoinEdges {
        fn of(pts: &[[f32; 2]]) -> Self {
            let n = pts.len();
            let next = |i: usize| pts[(i + 1) % n];
            let area: f32 = (0..n)
                .map(|i| pts[i][0] * next(i)[1] - next(i)[0] * pts[i][1])
                .sum();
            let sign = if area > 0.0 { 1.0 } else { -1.0 };
            Self(
                (0..n)
                    .filter_map(|i| {
                        let (ex, ey) = (next(i)[0] - pts[i][0], next(i)[1] - pts[i][1]);
                        let l = (ex * ex + ey * ey).sqrt();
                        (l >= 1e-9).then(|| (pts[i], [sign * ey / l, -sign * ex / l]))
                    })
                    .collect(),
            )
        }

        fn distance(&self, p: [f32; 2]) -> f32 {
            let last = self.0.len().saturating_sub(1);
            self.0
                .iter()
                .enumerate()
                .map(|(i, (q, m))| (i, (p[0] - q[0]) * m[0] + (p[1] - q[1]) * m[1]))
                .filter(|(i, v)| (*i != 0 && *i != last) || *v > 0.01)
                .fold(-sdf::FAR, |d, (_, v)| d.max(v))
        }
    }

    /// Distance to the join at vertex `a` between `z → a` and `a → b`.
    pub fn ref_join(
        p: [f32; 2],
        z: [f32; 2],
        a: [f32; 2],
        b: [f32; 2],
        hw: f32,
        join: u32,
        limit: f32,
    ) -> f32 {
        let (d0x, d0y) = (a[0] - z[0], a[1] - z[1]);
        let (d1x, d1y) = (b[0] - a[0], b[1] - a[1]);
        let (l0, l1) = (
            (d0x * d0x + d0y * d0y).sqrt(),
            (d1x * d1x + d1y * d1y).sqrt(),
        );
        if l0 < 1e-6 || l1 < 1e-6 {
            return sdf::FAR;
        }
        let (u0, u1) = ([d0x / l0, d0y / l0], [d1x / l1, d1y / l1]);
        let cr = u0[0] * u1[1] - u0[1] * u1[0];
        let dt = u0[0] * u1[0] + u0[1] * u1[1];
        if cr.abs() < 1e-4 && dt > 0.0 {
            return sdf::FAR;
        }
        if join == 1 {
            return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt() - hw;
        }
        let s = if cr > 0.0 { -1.0 } else { 1.0 };
        let n0 = [-u0[1] * s, u0[0] * s];
        let n1 = [-u1[1] * s, u1[0] * s];
        let o0 = [a[0] + n0[0] * hw, a[1] + n0[1] * hw];
        let o1 = [a[0] + n1[0] * hw, a[1] + n1[1] * hw];
        if join == 0 {
            let (mx, my) = (n0[0] + n1[0], n0[1] + n1[1]);
            let ml = (mx * mx + my * my).sqrt();
            if ml > 1e-6 {
                let cos_half = (n0[0] * mx + n0[1] * my) / ml;
                if cos_half > 1e-6 && 1.0 / cos_half <= limit {
                    let k = hw / cos_half / ml;
                    let m = [a[0] + mx * k, a[1] + my * k];
                    return ref_clip(sdf::convex(p, &[a, o0, m, o1]), p, &[a, o0, m, o1]);
                }
            }
        }
        ref_clip(sdf::convex(p, &[a, o0, o1]), p, &[a, o0, o1])
    }

    impl Canvas2D {
        fn stroke_runs_cpu_reference(
            &mut self,
            runs: &[Vec<StrokeVertex>],
            style: &StrokeStyle,
            hw: f32,
            paint: &VectorPaint,
        ) {
            let s = self.scale;
            let (cap, join, limit) = (style.cap.code(), style.join.code(), style.miter());
            let dash = style.dash_pattern();
            let ext = if join == 0 {
                hw * limit.max(1.5)
            } else {
                hw * 1.5
            } + 2.0;
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for v in runs.iter().flatten() {
                x0 = x0.min(v[0] * s);
                y0 = y0.min(v[1] * s);
                x1 = x1.max(v[0] * s);
                y1 = y1.max(v[1] * s);
            }
            if x0 > x1 {
                return;
            }
            let area = PxRect {
                x0: (x0 - ext).floor().max(-1.0e6) as i32,
                y0: (y0 - ext).floor().max(-1.0e6) as i32,
                x1: (x1 + ext).ceil().min(1.0e6) as i32,
                y1: (y1 + ext).ceil().min(1.0e6) as i32,
            }
            .intersect(self.clip)
            .intersect(self.full());
            if area.is_empty() {
                return;
            }
            let aw = (area.x1 - area.x0) as usize;
            let need = aw * (area.y1 - area.y0) as usize;
            if self.cov.len() < need {
                self.cov.resize(need, 0.0);
            }
            let px = |v: &StrokeVertex| [v[0] * s, v[1] * s];
            for run in runs {
                for i in 0..run.len().saturating_sub(3) {
                    let (z, a, b, n) = (
                        px(&run[i]),
                        px(&run[i + 1]),
                        px(&run[i + 2]),
                        px(&run[i + 3]),
                    );
                    let (sa, sb) = (run[i + 1][2], run[i + 2][2]);
                    let degenerate = |p: [f32; 2], q: [f32; 2]| {
                        (p[0] - q[0]).abs() < 1e-4 && (p[1] - q[1]).abs() < 1e-4
                    };
                    let start_cap = degenerate(z, a);
                    let end_cap = degenerate(b, n);
                    let with_join =
                        !start_cap && dash.as_ref().is_none_or(|d| sdf::dash_gap(sa, d) <= 0.0);
                    let seg = PxRect {
                        x0: (a[0].min(b[0]) - ext).floor() as i32,
                        y0: (a[1].min(b[1]) - ext).floor() as i32,
                        x1: (a[0].max(b[0]) + ext).ceil() as i32,
                        y1: (a[1].max(b[1]) + ext).ceil() as i32,
                    }
                    .intersect(area);
                    if seg.is_empty() {
                        continue;
                    }
                    for y in seg.y0..seg.y1 {
                        let row = (y - area.y0) as usize * aw;
                        for x in seg.x0..seg.x1 {
                            let p = [x as f32 + 0.5, y as f32 + 0.5];
                            let mut d = ref_segment(
                                p,
                                a,
                                b,
                                sa,
                                sb,
                                hw,
                                cap,
                                start_cap,
                                end_cap,
                                dash.as_ref(),
                            );
                            if with_join {
                                d = d.min(ref_join(p, z, a, b, hw, join, limit));
                            }
                            let c = sdf::coverage(d);
                            let cell = &mut self.cov[row + (x - area.x0) as usize];
                            if c > *cell {
                                *cell = c;
                            }
                        }
                    }
                }
            }
            let solid = match paint {
                VectorPaint::Solid(c) => Some(premul(*c, 1.0).map(f32::from)),
                _ => None,
            };
            let stops = paint.stops();
            for y in area.y0..area.y1 {
                let row = (y - area.y0) as usize * aw;
                for x in area.x0..area.x1 {
                    let cell = &mut self.cov[row + (x - area.x0) as usize];
                    let c = std::mem::take(cell);
                    if c > 1.0 / 512.0 {
                        let src = solid.unwrap_or_else(|| Self::paint_px(paint, &stops, s, x, y));
                        self.blend_at(x, y, src, c);
                    }
                }
            }
        }
    }

    fn lcg(state: &mut u64) -> f32 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((*state >> 40) as f32) / ((1u64 << 24) as f32)
    }

    /// A walk of `points` vertices whose turns are at most 100 degrees: a
    /// polyline with corners and long and very short segments, but no hairpin.
    fn scene(seed: u64, points: usize, closed: bool) -> Path2D {
        let mut s = seed;
        let mut p = Path2D::new();
        let (mut x, mut y, mut heading) = (30.0f32, 45.0f32, lcg(&mut s) * std::f32::consts::TAU);
        p.move_to(x, y);
        for _ in 1..points {
            heading += (lcg(&mut s) - 0.5) * 3.5;
            let step = if lcg(&mut s) < 0.3 {
                0.4 + lcg(&mut s) * 3.0
            } else {
                6.0 + lcg(&mut s) * 24.0
            };
            x = (x + heading.cos() * step).clamp(5.0, 115.0);
            y = (y + heading.sin() * step).clamp(5.0, 85.0);
            p.line_to(x, y);
        }
        if closed {
            p.close();
        }
        p
    }

    /// Points anywhere: very sharp turns, hairpins and near-straight runs.
    fn wild(seed: u64, points: usize, closed: bool) -> Path2D {
        let mut s = seed;
        let mut p = Path2D::new();
        p.move_to(10.0 + lcg(&mut s) * 80.0, 10.0 + lcg(&mut s) * 60.0);
        for _ in 1..points {
            let scale = if lcg(&mut s) < 0.3 { 4.0 } else { 40.0 };
            p.line_to(
                10.0 + lcg(&mut s) * scale + 30.0,
                10.0 + lcg(&mut s) * scale + 20.0,
            );
        }
        if closed {
            p.close();
        }
        p
    }

    /// A convex polygon of 3 to 8 vertices with some jitter in the radius.
    fn polygon(seed: u64) -> Path2D {
        let mut s = seed;
        let n = 3 + (seed as usize % 6);
        let mut p = Path2D::new();
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let r = 25.0 + lcg(&mut s) * 6.0;
            let (x, y) = (60.0 + a.cos() * r, 45.0 + a.sin() * r * 0.8);
            if i == 0 {
                p.move_to(x, y);
            } else {
                p.line_to(x, y);
            }
        }
        p.close();
        p
    }

    fn render(
        reference: bool,
        path: &Path2D,
        style: &StrokeStyle,
        paint: &VectorPaint,
        scale: f32,
    ) -> Vec<u8> {
        let mut cv = Canvas2D::new(120.0, 90.0, scale);
        cv.clear(CanvasColor::rgba(250, 250, 250, 255));
        let runs = stroke_runs(path);
        let hw = style.half_width_px(scale);
        if reference {
            cv.stroke_runs_cpu_reference(&runs, style, hw, paint);
        } else {
            cv.stroke_runs_cpu(&runs, style, hw, paint);
        }
        cv.pixels().to_vec()
    }

    #[test]
    fn the_tighter_stroke_draws_exactly_the_same_pixels_as_the_reference() {
        let paint = VectorPaint::Solid(CanvasColor::rgba(30, 90, 200, 220));
        let mut cases = 0;
        for seed in 1..=2u64 {
            let paths = [
                scene(seed, 3 + seed as usize * 3, false),
                wild(seed, 3 + seed as usize * 3, false),
                wild(seed, 3 + seed as usize * 3, true),
                polygon(seed),
            ];
            for (kind, path) in paths.into_iter().enumerate() {
                let closed = kind >= 2;
                for cap in [LineCap::Butt, LineCap::Square, LineCap::Round] {
                    for join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
                        for (width, limit) in [
                            (1.0, 4.0),
                            (3.0, 4.0),
                            (9.0, 10.0),
                            (14.0, 1.2),
                            (26.0, 4.0),
                        ] {
                            for dash in [Vec::new(), vec![7.0, 4.0]] {
                                let style = StrokeStyle::new(width)
                                    .with_cap(cap)
                                    .with_join(join)
                                    .with_miter_limit(limit)
                                    .with_dash(dash, 1.5);
                                for scale in [1.0, 2.0] {
                                    let new = render(false, &path, &style, &paint, scale);
                                    let old = render(true, &path, &style, &paint, scale);
                                    assert!(
                                        new == old,
                                        "seed {seed} closed {closed} {cap:?} {join:?} width {width} limit {limit} scale {scale}"
                                    );
                                    cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(cases > 1000, "{cases}");
    }

    /// A hairpin (the line comes back on itself, about 177 degrees) makes the
    /// join a nearly flat triangle. The result is the same as the reference
    /// (with the disk bound), and nothing is drawn beyond the stroke's reach.
    #[test]
    fn a_hairpin_draws_nothing_far_from_the_stroke() {
        let mut path = Path2D::new();
        path.move_to(72.0, 43.0);
        path.line_to(43.0, 32.0);
        path.line_to(65.0, 38.0);
        let style = StrokeStyle::new(3.0);
        let paint = VectorPaint::Solid(CanvasColor::rgba(0, 0, 0, 255));
        let new = render(false, &path, &style, &paint, 1.0);
        assert!(
            new == render(true, &path, &style, &paint, 1.0),
            "the hairpin renders differently"
        );
        let background = [250u8, 250, 250, 255];
        let segment_distance = |p: [f32; 2]| {
            let d = |a: [f32; 2], b: [f32; 2]| {
                let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
                let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / (abx * abx + aby * aby))
                    .clamp(0.0, 1.0);
                ((p[0] - a[0] - abx * t).powi(2) + (p[1] - a[1] - aby * t).powi(2)).sqrt()
            };
            d([72.0, 43.0], [43.0, 32.0]).min(d([43.0, 32.0], [65.0, 38.0]))
        };
        for y in 0..90usize {
            for x in 0..120usize {
                let i = (y * 120 + x) * 4;
                if new[i..i + 4] != background {
                    let d = segment_distance([x as f32 + 0.5, y as f32 + 0.5]);
                    assert!(
                        d <= 1.5 * 1.5 + 1.0,
                        "ink at ({x}, {y}), {d} px from the stroke"
                    );
                }
            }
        }
    }

    /// A smooth curve (a polyline with tiny turns) drew faint "whiskers"
    /// at every vertex: the join polygon's "distance" (the largest of its
    /// half-plane distances) underestimates far behind a flat polygon, so a
    /// black stroke of width 2 left up to 45 percent ink 10 px from the curve.
    /// No pixel farther than the stroke's reach may have ink.
    #[test]
    fn a_smooth_curve_has_no_whiskers() {
        for (n, width) in [(200usize, 2.0f32), (2000, 2.0), (200, 14.0), (60, 6.0)] {
            let mut cv = Canvas2D::new(300.0, 300.0, 1.0);
            cv.clear(CanvasColor::rgba(255, 255, 255, 255));
            let mut p = Path2D::new();
            for i in 0..=n {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                let (x, y) = (150.0 + 100.0 * a.cos(), 150.0 + 100.0 * a.sin());
                if i == 0 {
                    p.move_to(x, y);
                } else {
                    p.line_to(x, y);
                }
            }
            cv.stroke_path(
                &p,
                &StrokeStyle::new(width),
                &VectorPaint::Solid(CanvasColor::rgba(0, 0, 0, 255)),
            );
            let reach = width * 0.5 + 1.5;
            for y in 0..300u32 {
                for x in 0..300u32 {
                    let r = (((x as f32 + 0.5) - 150.0).powi(2)
                        + ((y as f32 + 0.5) - 150.0).powi(2))
                    .sqrt();
                    if (r - 100.0).abs() > reach {
                        let px = cv.pixel(x, y).unwrap_or([255; 4]);
                        assert_eq!(
                            px[0],
                            255,
                            "ink at ({x}, {y}), {} px from the curve: {n} vertices, width {width}",
                            (r - 100.0).abs()
                        );
                    }
                }
            }
        }
    }

    /// The cut between two segments is not an edge of the stroke: smoothing it
    /// left a lighter dot at every vertex of a sampled curve.
    #[test]
    fn a_sampled_curve_has_no_dots_at_its_vertices() {
        for join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
            for (n, width) in [(24usize, 3.0f32), (90, 3.0), (300, 4.0), (2000, 14.0)] {
                let mut cv = Canvas2D::new(120.0, 120.0, 1.0);
                let mut p = Path2D::new();
                p.move_to(105.0, 60.0);
                for i in 1..n {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    p.line_to(60.0 + 45.0 * a.cos(), 60.0 + 45.0 * a.sin());
                }
                p.close();
                // The chords run this far inside the circle.
                let sagitta = 45.0 * (1.0 - (std::f32::consts::PI / n as f32).cos());
                cv.stroke_path(
                    &p,
                    &StrokeStyle::new(width).with_join(join),
                    &VectorPaint::Solid(CanvasColor::rgba(255, 255, 255, 128)),
                );
                let mut inside = 0;
                for y in 0..120u32 {
                    for x in 0..120u32 {
                        let r = (x as f32 + 0.5 - 60.0).hypot(y as f32 + 0.5 - 60.0);
                        if (r - 45.0).abs() < width * 0.5 - 0.75 - sagitta {
                            inside += 1;
                            let alpha = cv.pixel(x, y).unwrap_or([0; 4])[3];
                            assert!(
                                alpha.abs_diff(128) <= 1,
                                "alpha {alpha} at ({x}, {y}): {join:?}, {n} vertices, width {width}"
                            );
                        }
                    }
                }
                assert!(inside > 150, "{inside}");
            }
        }
    }

    /// The miter tip is the only part of a stroke that reaches further than
    /// `hw * 1.5` from its segment: a sharp spike must still be drawn.
    #[test]
    fn a_sharp_miter_tip_is_still_drawn() {
        let mut p = Path2D::new();
        p.move_to(20.0, 70.0);
        p.line_to(60.0, 40.0);
        p.line_to(20.0, 12.0);
        let style = StrokeStyle::new(10.0).with_miter_limit(10.0);
        let paint = VectorPaint::Solid(CanvasColor::rgba(0, 0, 0, 255));
        let new = render(false, &p, &style, &paint, 1.0);
        assert!(new == render(true, &p, &style, &paint, 1.0));
        let px = |x: usize, y: usize| new[(y * 120 + x) * 4];
        // The tip sticks out to the right of the vertex (60, 40) by about 6 px.
        assert!(px(64, 40) < 128, "the miter tip is missing");
    }
}
