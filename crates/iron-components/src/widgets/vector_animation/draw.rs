//! One frame of an animation as a vector scene.
use super::model::{Animation, Content, Layer, Paint, Position, Shape, Transform};
use super::value::{Curve, Four, Track};
use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::vector::MAX_STOPS;
use iron_engine_core::scene::{
    Affine2, CanvasColor, GradientStop, Path2D, StrokeStyle, VectorDraw, VectorItem, VectorPaint,
    VectorScene,
};
use std::sync::Arc;

/// Compositions inside compositions, groups in groups, parents of parents.
const MAX_DEPTH: usize = 32;
/// Most draws of a frame: nested compositions can multiply.
const MAX_DRAWS: usize = 20_000;

/// Where and how something is drawn.
#[derive(Clone)]
struct Place {
    matrix: Affine2,
    alpha: f32,
    clip: Option<LayoutRect>,
    clip_path: Option<Arc<Path2D>>,
}

/// Frame `frame` of `animation`, fitted in the middle of `size` dp.
pub(super) fn scene(
    animation: &Animation,
    frame: f32,
    size: [f32; 2],
    previous: Option<&VectorScene>,
) -> VectorScene {
    let ([width, height], [box_width, box_height]) = (animation.size, size);
    let fit = (box_width / width).min(box_height / height);
    let (x, y) = (
        (box_width - width * fit) / 2.0,
        (box_height - height * fit) / 2.0,
    );
    let mut drawing = Drawing {
        animation,
        draws: Vec::new(),
        steps: 0,
    };
    let place = Place {
        matrix: Affine2::scale(fit, fit).then(Affine2::translation(x, y)),
        alpha: 1.0,
        clip: Some(LayoutRect::new(x, y, width * fit, height * fit)),
        clip_path: None,
    };
    drawing.layers(&animation.layers, frame, &place, 0);
    let mut scene = match previous {
        Some(previous) => VectorScene::next_of(previous, box_width, box_height),
        None => VectorScene::new(box_width, box_height),
    };
    for draw in drawing.draws {
        scene.push(draw);
    }
    scene
}

struct Drawing<'a> {
    animation: &'a Animation,
    draws: Vec<VectorDraw>,
    /// Layers visited, to end a file whose compositions multiply.
    steps: usize,
}

fn first(track: &Track<Four>, frame: f32) -> f32 {
    track.at(frame).map_or(0.0, |[value, ..]| value)
}

impl Transform {
    fn matrix(&self, frame: f32) -> Affine2 {
        let [ax, ay, ..] = self.anchor.at(frame).unwrap_or_default();
        let (x, y) = match &self.position {
            Position::Both(track) => {
                let [x, y, ..] = track.place(frame).unwrap_or_default();
                (x, y)
            }
            Position::Split(x, y) => (first(x, frame), first(y, frame)),
        };
        let [sx, sy, ..] = self.scale.at(frame).unwrap_or([100.0; 4]);
        Affine2::translation(-ax, -ay)
            .then(Affine2::scale(sx / 100.0, sy / 100.0))
            .then(Affine2::rotation(first(&self.rotation, frame).to_radians()))
            .then(Affine2::translation(x, y))
    }

    fn alpha(&self, frame: f32) -> f32 {
        (first(&self.opacity, frame) / 100.0).clamp(0.0, 1.0)
    }
}

impl Drawing<'_> {
    /// The first layer is on top.
    fn layers(&mut self, layers: &[Layer], frame: f32, place: &Place, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for layer in layers.iter().rev() {
            self.steps += 1;
            let [from, to] = layer.shown;
            if frame < from || frame >= to || self.steps > MAX_DRAWS {
                continue;
            }
            let mut matrix = layer.transform.matrix(frame);
            let mut parent = layer.parent;
            for _ in 0..MAX_DEPTH {
                let above = parent.and_then(|index| layers.iter().find(|l| l.index == Some(index)));
                let Some(above) = above else { break };
                matrix = matrix.then(above.transform.matrix(frame));
                parent = above.parent;
            }
            let mut inside = place.clone();
            inside.matrix = matrix.then(place.matrix);
            inside.alpha *= layer.transform.alpha(frame);
            if inside.alpha <= 0.0 {
                continue;
            }
            if let Some(mask) = layer.mask.as_ref().and_then(|mask| mask.at(frame)) {
                inside.clip_path = Some(Arc::new(path(&mask, inside.matrix)));
            }
            match &layer.content {
                Content::Empty => {}
                Content::Solid { size, color } => {
                    let area = rect_curve([0.0, 0.0], *size);
                    let paint = VectorPaint::Solid(color_of(*color, inside.alpha));
                    let path = path(&area, inside.matrix);
                    self.push(VectorItem::Fill { path, paint }, &inside);
                }
                Content::Shapes(shapes) => {
                    let mut items = Vec::new();
                    paint_group(shapes, frame, &inside, &mut items, 0);
                    for item in items.into_iter().rev() {
                        self.push(item, &inside);
                    }
                }
                Content::Nested {
                    asset,
                    size: [width, height],
                } => {
                    if let Some(layers) = self.animation.assets.get(asset) {
                        let area = LayoutRect::new(0.0, 0.0, *width, *height);
                        let area = inside.matrix.bounds(area);
                        inside.clip = Some(inside.clip.map_or(area, |clip| clip.intersect(area)));
                        let own = (frame - layer.start) / layer.stretch;
                        self.layers(layers, own, &inside, depth + 1);
                    }
                }
            }
        }
    }

    fn push(&mut self, item: VectorItem, place: &Place) {
        if self.draws.len() < MAX_DRAWS {
            let mut draw = VectorDraw::new(item);
            draw.clip = place.clip;
            draw.clip_path.clone_from(&place.clip_path);
            self.draws.push(draw);
        }
    }
}

/// Paints the shapes of a group, the top one first, and returns its paths: a
/// paint of an outer group after it covers them too.
fn paint_group(
    shapes: &[Shape],
    frame: f32,
    place: &Place,
    out: &mut Vec<VectorItem>,
    depth: usize,
) -> Vec<(Curve, Affine2)> {
    let mut paths: Vec<(Curve, Affine2)> = Vec::new();
    if depth > MAX_DEPTH {
        return paths;
    }
    // A trim comes after the paths, and before the paints or after them.
    let trims: Vec<[f32; 3]> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Trim(range) => Some(range.each_ref().map(|track| first(track, frame))),
            _ => None,
        })
        .collect();
    let pair = |track: &Track<Four>| {
        let [x, y, ..] = track.place(frame).unwrap_or_default();
        [x, y]
    };
    for shape in shapes {
        let curve = match shape {
            Shape::Group(shapes, transform) => {
                let mut inside = place.clone();
                inside.matrix = transform.matrix(frame).then(place.matrix);
                inside.alpha *= transform.alpha(frame);
                paths.extend(paint_group(shapes, frame, &inside, out, depth + 1));
                continue;
            }
            Shape::Path(track) => match track.at(frame) {
                Some(curve) => curve,
                None => continue,
            },
            Shape::Rect {
                center,
                size,
                radius,
            } => {
                let ([x, y], [w, h]) = (pair(center), pair(size));
                let radius = first(radius, frame).min(w.min(h) / 2.0);
                let corner = [x - w / 2.0, y - h / 2.0];
                match radius > 0.0 {
                    true => round_rect_curve(corner, [w, h], radius),
                    false => rect_curve(corner, [w, h]),
                }
            }
            Shape::Ellipse { center, size } => {
                let [w, h] = pair(size);
                ellipse_curve(pair(center), [w / 2.0, h / 2.0])
            }
            Shape::Star {
                center,
                points,
                rotation,
                outer,
                inner,
            } => star_curve(
                pair(center),
                first(points, frame),
                first(rotation, frame),
                first(outer, frame),
                inner.as_ref().map(|inner| first(inner, frame)),
            ),
            Shape::Fill {
                paint,
                opacity,
                even_odd,
            } => {
                let alpha = place.alpha * first(opacity, frame) / 100.0;
                if let Some(paint) = paint_of(paint, frame, place.matrix, alpha) {
                    let path = trimmed(&paths, &trims);
                    out.push(match even_odd {
                        true => VectorItem::FillEvenOdd { path, paint },
                        false => VectorItem::Fill { path, paint },
                    });
                }
                continue;
            }
            Shape::Stroke(stroke) => {
                let alpha = place.alpha * first(&stroke.opacity, frame) / 100.0;
                let scale = scale_of(place.matrix);
                let width = first(&stroke.width, frame) * scale;
                let length = |track: &Track<Four>| first(track, frame) * scale;
                let paint = paint_of(&stroke.paint, frame, place.matrix, alpha);
                if let Some(paint) = paint.filter(|_| width > 0.0) {
                    out.push(VectorItem::Stroke {
                        path: trimmed(&paths, &trims),
                        style: StrokeStyle {
                            width,
                            cap: stroke.cap,
                            join: stroke.join,
                            miter_limit: stroke.miter,
                            dash: stroke.dash.iter().map(|d| length(d).max(0.0)).collect(),
                            dash_offset: stroke.dash_offset.as_ref().map_or(0.0, length),
                        },
                        paint,
                    });
                }
                continue;
            }
            Shape::Trim(_) => continue,
        };
        paths.push((curve, place.matrix));
    }
    paths
}

/// How much a length grows under `matrix`, on average of the two sides.
fn scale_of(matrix: Affine2) -> f32 {
    let [a, b, c, d, ..] = matrix.0;
    (a * d - b * c).abs().sqrt()
}

fn color_of([r, g, b, _]: Four, alpha: f32) -> CanvasColor {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    CanvasColor::rgba(byte(r), byte(g), byte(b), byte(alpha))
}

/// `None` when nothing would show.
fn paint_of(paint: &Paint, frame: f32, matrix: Affine2, alpha: f32) -> Option<VectorPaint> {
    if alpha.is_nan() || alpha <= 0.0 {
        return None;
    }
    let (colors, stops, from, to, radial) = match paint {
        Paint::Color(color) => {
            return Some(VectorPaint::Solid(color_of(color.at(frame)?, alpha)));
        }
        Paint::Gradient {
            colors,
            stops,
            from,
            to,
            radial,
        } => (*colors, stops, from, to, *radial),
    };
    let numbers = stops.at(frame)?;
    let (colors, alphas) = numbers.split_at(numbers.len().min(colors * 4));
    let alphas = alphas.as_chunks::<2>().0;
    let alpha_at = |offset: f32| {
        let after = alphas.partition_point(|[at, _]| *at <= offset);
        let before = after.checked_sub(1).and_then(|i| alphas.get(i));
        match (before, alphas.get(after)) {
            (Some([x0, a0]), Some([x1, a1])) => {
                a0 + (a1 - a0) * (offset - x0) / (x1 - x0).max(1e-6)
            }
            (Some([_, a]), None) | (None, Some([_, a])) => *a,
            (None, None) => 1.0,
        }
    };
    let stops = colors.as_chunks::<4>().0.iter().take(MAX_STOPS);
    let stops = stops.map(|&[offset, r, g, b]| {
        let color = color_of([r, g, b, 1.0], alpha * alpha_at(offset));
        GradientStop::new(offset, color)
    });
    let stops = stops.collect();
    let on = |track: &Track<Four>| {
        let [x, y, ..] = track.at(frame).unwrap_or_default();
        <(f32, f32)>::from(matrix.point(x, y))
    };
    let (from, to) = (on(from), on(to));
    Some(match radial {
        true => VectorPaint::Radial {
            center: from,
            radius: (to.0 - from.0).hypot(to.1 - from.1),
            stops,
        },
        false => VectorPaint::Linear { from, to, stops },
    })
}

fn path(curve: &Curve, matrix: Affine2) -> Path2D {
    let mut path = Path2D::new();
    add(&mut path, curve, matrix);
    path
}

fn add(path: &mut Path2D, curve: &Curve, matrix: Affine2) {
    let on = |[x, y]: [f32; 2]| <(f32, f32)>::from(matrix.point(x, y));
    let Some(&[start, ..]) = curve.points.first() else {
        return;
    };
    let (x, y) = on(start);
    path.move_to(x, y);
    let next = curve.points.iter().skip(1).chain(curve.points.first());
    let sides = curve.points.len() - usize::from(!curve.closed);
    for (from, to) in curve.points.iter().zip(next).take(sides) {
        let (&[a, _, leave], &[b, arrive, _]) = (from, to);
        let (x, y) = on(b);
        if a == leave && b == arrive {
            path.line_to(x, y);
        } else {
            let ((x1, y1), (x2, y2)) = (on(leave), on(arrive));
            path.cubic_to(x1, y1, x2, y2, x, y);
        }
    }
    if curve.closed {
        path.close();
    }
}

/// The paths as one, each cut to what the trims leave of it.
fn trimmed(paths: &[(Curve, Affine2)], trims: &[[f32; 3]]) -> Path2D {
    let mut all = Path2D::new();
    for (curve, matrix) in paths {
        add(&mut all, curve, *matrix);
    }
    trims.iter().fold(all, |path, trim| cut(&path, *trim))
}

/// What is between `start` and `end` percent of each contour, moved by
/// `offset` degrees of it.
fn cut(path: &Path2D, [start, end, offset]: [f32; 3]) -> Path2D {
    let [start, end] = [start.min(end), start.max(end)].map(|v| (v / 100.0).clamp(0.0, 1.0));
    if end - start >= 1.0 {
        return path.clone();
    }
    let mut out = Path2D::new();
    if end - start <= 1e-5 {
        return out;
    }
    let from = (start + offset / 360.0).rem_euclid(1.0);
    let to = from + (end - start);
    for (points, closed) in path.contours_closed() {
        let ring = points.iter().chain(points.first().filter(|_| closed));
        let points: Vec<(f32, f32)> = ring.copied().collect();
        let sides = || points.iter().zip(points.iter().skip(1));
        let long = |(p, q): (&(f32, f32), &(f32, f32))| (q.0 - p.0).hypot(q.1 - p.1);
        let total: f32 = sides().map(long).sum();
        if total <= 0.0 {
            continue;
        }
        // Past the end it goes on from the start, joined when it is closed.
        let mut pen = false;
        for lap in [0.0, 1.0] {
            let [from, to] = [from - lap, to - lap].map(|v| v.clamp(0.0, 1.0) * total);
            pen &= closed;
            let mut passed = 0.0;
            for (p, q) in sides() {
                let length = long((p, q));
                let [a, b] = [from - passed, to - passed].map(|v| v.clamp(0.0, length));
                passed += length;
                if b <= a {
                    continue;
                }
                let on = |at: f32| {
                    let t = at / length;
                    (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
                };
                if !pen {
                    let (x, y) = on(a);
                    out.move_to(x, y);
                    pen = true;
                }
                let (x, y) = on(b);
                out.line_to(x, y);
            }
        }
    }
    out
}

fn straight(points: impl Iterator<Item = [f32; 2]>) -> Curve {
    Curve {
        points: points.map(|at| [at; 3]).collect(),
        closed: true,
    }
}

/// From the top right corner, where a trim starts to count.
fn rect_curve([x, y]: [f32; 2], [w, h]: [f32; 2]) -> Curve {
    straight([[x + w, y], [x + w, y + h], [x, y + h], [x, y]].into_iter())
}

/// Pull of a quarter of a circle of radius 1.
const QUARTER: f32 = 0.552_284_8;

fn round_rect_curve([x, y]: [f32; 2], [w, h]: [f32; 2], r: f32) -> Curve {
    let k = r * QUARTER;
    let (right, bottom) = (x + w, y + h);
    // A vertex and how far the curves before and after it are pulled.
    let vertex = |x: f32, y: f32, [bx, by]: [f32; 2], [ax, ay]: [f32; 2]| {
        [[x, y], [x + bx, y + by], [x + ax, y + ay]]
    };
    let none = [0.0, 0.0];
    Curve {
        points: vec![
            vertex(right, y + r, [0.0, -k], none),
            vertex(right, bottom - r, none, [0.0, k]),
            vertex(right - r, bottom, [k, 0.0], none),
            vertex(x + r, bottom, none, [-k, 0.0]),
            vertex(x, bottom - r, [0.0, k], none),
            vertex(x, y + r, none, [0.0, -k]),
            vertex(x + r, y, [-k, 0.0], none),
            vertex(right - r, y, none, [k, 0.0]),
        ],
        closed: true,
    }
}

fn ellipse_curve([x, y]: [f32; 2], [rx, ry]: [f32; 2]) -> Curve {
    let (kx, ky) = (rx * QUARTER, ry * QUARTER);
    Curve {
        points: vec![
            [[x, y - ry], [x - kx, y - ry], [x + kx, y - ry]],
            [[x + rx, y], [x + rx, y - ky], [x + rx, y + ky]],
            [[x, y + ry], [x + kx, y + ry], [x - kx, y + ry]],
            [[x - rx, y], [x - rx, y + ky], [x - rx, y - ky]],
        ],
        closed: true,
    }
}

fn star_curve([x, y]: [f32; 2], points: f32, turn: f32, outer: f32, inner: Option<f32>) -> Curve {
    let points = points.clamp(0.0, 256.0).round() as usize;
    let count = points * if inner.is_some() { 2 } else { 1 };
    straight((0..count).map(|i| {
        let angle = (turn - 90.0 + 360.0 * i as f32 / count as f32).to_radians();
        let radius = inner.filter(|_| i % 2 == 1).unwrap_or(outer);
        [x + angle.cos() * radius, y + angle.sin() * radius]
    }))
}
