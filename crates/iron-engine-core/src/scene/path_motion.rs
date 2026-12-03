//! Measuring paths and animating along them: [`PathMeasure`] reads length,
//! points and tangents, [`PathTrim`] cuts a stroke, [`MotionPath`] gives the
//! pose of something travelling a path and [`PathMorph`] turns one shape into
//! another.
// Hot per-frame path: every index comes from the same loop over the same buffers.
#![allow(clippy::indexing_slicing)]

use super::canvas::Path2D;
use md3_design::motion::Interpolate;

const EPSILON: f32 = 1e-6;
/// Points of the coarse outline used to pick where two closed contours meet.
const ALIGN_SAMPLES: usize = 64;
/// A bend sharper than this (radians) is a corner, which a morph keeps exact.
const CORNER_ANGLE: f32 = 15.0 * std::f32::consts::PI / 180.0;
/// Default number of points along each contour of a morph.
const DEFAULT_MORPH_POINTS: usize = 128;

type Point = [f32; 2];

fn lerp(a: Point, b: Point, t: f32) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn distance_sq(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

/// One contour with the distance walked up to each point. A closed contour
/// repeats its first point at the end.
#[derive(Debug, Clone, PartialEq)]
struct Contour {
    points: Vec<Point>,
    lengths: Vec<f32>,
    closed: bool,
}

impl Contour {
    fn new(source: &[(f32, f32)], closed: bool) -> Option<Self> {
        let mut points: Vec<Point> = Vec::with_capacity(source.len() + 1);
        for &(x, y) in source {
            if !(x.is_finite() && y.is_finite()) {
                continue;
            }
            if points
                .last()
                .is_none_or(|last| distance_sq(*last, [x, y]) > EPSILON * EPSILON)
            {
                points.push([x, y]);
            }
        }
        if points.len() < 2 {
            return None;
        }
        if closed {
            let first = points[0];
            if distance_sq(first, points[points.len() - 1]) > EPSILON * EPSILON {
                points.push(first);
            }
        }
        let mut walked = 0.0;
        let mut lengths = Vec::with_capacity(points.len());
        lengths.push(0.0);
        for pair in points.windows(2) {
            walked += distance_sq(pair[0], pair[1]).sqrt();
            lengths.push(walked);
        }
        Some(Self {
            points,
            lengths,
            closed,
        })
    }

    fn length(&self) -> f32 {
        self.lengths.last().copied().unwrap_or(0.0)
    }

    /// The point `s` along the contour, wrapping on a closed one.
    fn point(&self, s: f32) -> Point {
        let total = self.length();
        let s = if self.closed && total > 0.0 {
            s.rem_euclid(total)
        } else {
            s.clamp(0.0, total)
        };
        let next = self
            .lengths
            .partition_point(|length| *length < s)
            .clamp(1, self.points.len() - 1);
        let span = self.lengths[next] - self.lengths[next - 1];
        let t = if span > 0.0 {
            (s - self.lengths[next - 1]) / span
        } else {
            0.0
        };
        lerp(self.points[next - 1], self.points[next], t)
    }

    /// Direction of travel at `s`, read across a short span so that a curve
    /// flattened into straight pieces still turns smoothly.
    fn tangent(&self, s: f32) -> Point {
        let total = self.length();
        let reach = (total * 0.002).min(0.5);
        let (back, ahead) = if self.closed {
            (s - reach, s + reach)
        } else {
            ((s - reach).max(0.0), (s + reach).min(total))
        };
        let (a, b) = (self.point(back), self.point(ahead));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if length > EPSILON {
            [dx / length, dy / length]
        } else {
            [1.0, 0.0]
        }
    }

    /// Appends the piece from `from` to `to` (both in `0..=length`).
    fn emit(&self, from: f32, to: f32, joined: bool, out: &mut Path2D) {
        let start = self.point_clamped(from);
        if joined {
            out.line_to(start[0], start[1]);
        } else {
            out.move_to(start[0], start[1]);
        }
        for (point, length) in self.points.iter().zip(&self.lengths) {
            if *length > from + EPSILON && *length < to - EPSILON {
                out.line_to(point[0], point[1]);
            }
        }
        let end = self.point_clamped(to);
        out.line_to(end[0], end[1]);
    }

    /// Like [`point`](Self::point), but the very end of a closed contour is
    /// its last point instead of wrapping to the first.
    fn point_clamped(&self, s: f32) -> Point {
        if s >= self.length() {
            self.points[self.points.len() - 1]
        } else {
            self.point(s)
        }
    }

    fn signed_area(&self) -> f32 {
        let mut area = 0.0;
        for pair in self.points.windows(2) {
            area += pair[0][0] * pair[1][1] - pair[1][0] * pair[0][1];
        }
        if let (Some(first), Some(last)) = (self.points.first(), self.points.last()) {
            area += last[0] * first[1] - first[0] * last[1];
        }
        area * 0.5
    }

    fn centroid(&self) -> Point {
        let count = self.points.len().max(1) as f32;
        let sum = self
            .points
            .iter()
            .fold([0.0, 0.0], |sum, p| [sum[0] + p[0], sum[1] + p[1]]);
        [sum[0] / count, sum[1] / count]
    }

    /// Fractions of the length at which the contour bends sharply.
    fn corners(&self) -> Vec<f32> {
        let total = self.length();
        if total <= 0.0 {
            return Vec::new();
        }
        let n = self.points.len();
        let (first, last) = if self.closed { (0, n - 1) } else { (1, n - 1) };
        let mut out = Vec::new();
        for i in first..last {
            let before = if i == 0 {
                self.points[n - 2]
            } else {
                self.points[i - 1]
            };
            let (here, after) = (self.points[i], self.points[i + 1]);
            let incoming = (here[1] - before[1]).atan2(here[0] - before[0]);
            let outgoing = (after[1] - here[1]).atan2(after[0] - here[0]);
            let turn = (outgoing - incoming + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            if turn.abs() > CORNER_ANGLE {
                out.push(self.lengths[i] / total);
            }
        }
        out
    }

    fn reversed(&self) -> Self {
        let points: Vec<Point> = self.points.iter().rev().copied().collect();
        let total = self.length();
        let lengths = self.lengths.iter().rev().map(|l| total - l).collect();
        Self {
            points,
            lengths,
            closed: self.closed,
        }
    }
}

fn contours_of(path: &Path2D, force_closed: Option<bool>) -> Vec<Contour> {
    path.contours_closed()
        .filter_map(|(points, closed)| {
            Contour::new(
                points,
                force_closed.map_or(closed, |force| force && points.len() >= 3),
            )
        })
        .collect()
}

/// A path measured once, to ask for lengths, points and directions.
///
/// Positions are fractions of the whole length, from 0 to 1; values outside
/// that range and `NaN` read the nearest end. Separate contours are walked one
/// after the other.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PathMeasure {
    contours: Vec<Contour>,
    /// Distance walked before each contour.
    starts: Vec<f32>,
    length: f32,
}

impl PathMeasure {
    /// Measures `path`.
    pub fn new(path: &Path2D) -> Self {
        let contours = contours_of(path, None);
        let mut starts = Vec::with_capacity(contours.len());
        let mut length = 0.0;
        for contour in &contours {
            starts.push(length);
            length += contour.length();
        }
        Self {
            contours,
            starts,
            length,
        }
    }

    /// Length of all contours together.
    pub fn length(&self) -> f32 {
        self.length
    }

    fn locate(&self, position: f32) -> Option<(&Contour, f32)> {
        let position = if position.is_nan() {
            0.0
        } else {
            position.clamp(0.0, 1.0)
        };
        let walked = position * self.length;
        let index = self
            .starts
            .partition_point(|start| *start <= walked)
            .saturating_sub(1);
        let contour = self.contours.get(index)?;
        Some((contour, (walked - self.starts[index]).min(contour.length())))
    }

    /// The point at `position`, or the origin if the path is empty.
    pub fn point_at(&self, position: f32) -> [f32; 2] {
        self.locate(position)
            .map_or([0.0, 0.0], |(contour, s)| contour.point_clamped(s))
    }

    /// The unit direction of travel at `position`.
    pub fn tangent_at(&self, position: f32) -> [f32; 2] {
        self.locate(position)
            .map_or([1.0, 0.0], |(contour, s)| contour.tangent(s))
    }

    /// The direction of travel at `position`, in radians.
    pub fn angle_at(&self, position: f32) -> f32 {
        let tangent = self.tangent_at(position);
        tangent[1].atan2(tangent[0])
    }

    /// Writes the stretch between two distances from the start into `out`.
    fn emit_range(&self, from: f32, to: f32, joined: bool, out: &mut Path2D) {
        let mut joined = joined;
        for (contour, start) in self.contours.iter().zip(&self.starts) {
            let local_from = (from - start).max(0.0);
            let local_to = (to - start).min(contour.length());
            if local_to - local_from > EPSILON {
                contour.emit(local_from, local_to, joined, out);
                joined = false;
            }
        }
    }
}

/// The visible stretch of a path, as fractions of its length: animate `end`
/// from 0 to 1 and the stroke draws itself.
///
/// It blends, so a `Tween<PathTrim>` works. Stroke the path it returns as any
/// other, and caps and joins stay correct at the cut ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathTrim {
    /// Where the visible stretch starts.
    pub start: f32,
    /// Where the visible stretch ends.
    pub end: f32,
    /// Moves the stretch along the path; it wraps around, which is what makes
    /// a dash run around a loop.
    pub offset: f32,
}

impl Default for PathTrim {
    /// The whole path.
    fn default() -> Self {
        Self::new(0.0, 1.0)
    }
}

impl PathTrim {
    /// Shows from `start` to `end`.
    pub fn new(start: f32, end: f32) -> Self {
        Self {
            start,
            end,
            offset: 0.0,
        }
    }

    /// Moves the visible stretch along the path.
    #[must_use]
    pub fn with_offset(mut self, offset: f32) -> Self {
        self.offset = offset;
        self
    }

    /// The trimmed copy of `path`.
    pub fn apply_to(&self, path: &Path2D) -> Path2D {
        let mut out = Path2D::new();
        self.write(&PathMeasure::new(path), &mut out);
        out
    }

    /// Writes the trimmed path to `out`, keeping its memory. Measure once and
    /// call this every frame.
    pub fn write(&self, measure: &PathMeasure, out: &mut Path2D) {
        out.clear();
        let (start, end) = (
            self.start.min(self.end) + self.offset,
            self.start.max(self.end) + self.offset,
        );
        let span = (end - start).clamp(0.0, 1.0);
        let total = measure.length();
        if !span.is_finite() || total <= 0.0 || span * total <= EPSILON {
            return;
        }
        if span >= 1.0 {
            for contour in &measure.contours {
                contour.emit(0.0, contour.length(), false, out);
                if contour.closed {
                    out.close();
                }
            }
            return;
        }
        let from = start.rem_euclid(1.0);
        let to = from + span;
        if to <= 1.0 {
            measure.emit_range(from * total, to * total, false, out);
            return;
        }
        measure.emit_range(from * total, total, false, out);
        // Crossing the seam of a single closed contour is one continuous line.
        let seam = matches!(measure.contours.as_slice(), [only] if only.closed);
        measure.emit_range(0.0, (to - 1.0) * total, seam, out);
    }
}

impl Interpolate for PathTrim {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        Self {
            start: self.start.interpolate(&to.start, t),
            end: self.end.interpolate(&to.end, t),
            offset: self.offset.interpolate(&to.offset, t),
        }
    }
}

/// Where something travelling a path is at a given moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MotionPathPose {
    /// Horizontal position.
    pub x: f32,
    /// Vertical position.
    pub y: f32,
    /// Rotation in radians; 0 unless the path turns its traveller.
    pub rotation: f32,
}

/// A route to follow: gives the position and, optionally, the rotation that
/// keeps the traveller pointing where it is going.
#[derive(Debug, Clone, PartialEq)]
pub struct MotionPath {
    measure: PathMeasure,
    range: [f32; 2],
    auto_rotate: bool,
    rotation_offset: f32,
    relative: bool,
}

impl MotionPath {
    /// The whole of `path`, without rotating.
    pub fn new(path: &Path2D) -> Self {
        Self {
            measure: PathMeasure::new(path),
            range: [0.0, 1.0],
            auto_rotate: false,
            rotation_offset: 0.0,
            relative: false,
        }
    }

    /// Travels only between two fractions of the path; `start > end` goes backward.
    #[must_use]
    pub fn with_range(mut self, start: f32, end: f32) -> Self {
        self.range = [start, end];
        self
    }

    /// Turns the traveller to face the direction of travel.
    #[must_use]
    pub fn with_auto_rotate(mut self, rotate: bool) -> Self {
        self.auto_rotate = rotate;
        self
    }

    /// Added to the automatic rotation, in radians: for art drawn pointing
    /// somewhere other than to the right.
    #[must_use]
    pub fn with_rotation_offset(mut self, radians: f32) -> Self {
        self.rotation_offset = radians;
        self
    }

    /// Measures positions from the start of the route, so a widget that
    /// follows it does not jump to the route's coordinates first.
    #[must_use]
    pub fn with_relative(mut self, relative: bool) -> Self {
        self.relative = relative;
        self
    }

    /// The measure of the route.
    pub fn measure(&self) -> &PathMeasure {
        &self.measure
    }

    /// The pose at `progress`, from 0 to 1 along the range.
    pub fn pose_at(&self, progress: f32) -> MotionPathPose {
        let progress = if progress.is_nan() { 0.0 } else { progress };
        let position = self.range[0] + (self.range[1] - self.range[0]) * progress;
        let point = self.measure.point_at(position);
        let origin = if self.relative {
            self.measure.point_at(self.range[0])
        } else {
            [0.0, 0.0]
        };
        let mut rotation = 0.0;
        if self.auto_rotate {
            rotation = self.measure.angle_at(position) + self.rotation_offset;
            if self.range[1] < self.range[0] {
                rotation += std::f32::consts::PI;
            }
        }
        MotionPathPose {
            x: point[0] - origin[0],
            y: point[1] - origin[1],
            rotation,
        }
    }
}

/// One contour pair, resampled so that point `i` of one becomes point `i` of
/// the other.
#[derive(Debug, Clone, PartialEq)]
struct MorphContour {
    from: Vec<Point>,
    to: Vec<Point>,
    closed: bool,
}

fn resample(contour: &Contour, fractions: impl Iterator<Item = f32>) -> Vec<Point> {
    let total = contour.length();
    fractions.map(|f| contour.point(f * total)).collect()
}

fn uniform_fractions(count: usize, closed: bool) -> impl Iterator<Item = f32> {
    let divisor = if closed {
        count
    } else {
        count.saturating_sub(1)
    }
    .max(1) as f32;
    (0..count).map(move |i| i as f32 / divisor)
}

fn sum_distance(a: &[Point], b: &[Point]) -> f32 {
    a.iter().zip(b).map(|(p, q)| distance_sq(*p, *q)).sum()
}

fn pair_closed(a: &Contour, b: &Contour, samples: usize) -> MorphContour {
    let flipped;
    let b = if (a.signed_area() < 0.0) != (b.signed_area() < 0.0) {
        flipped = b.reversed();
        &flipped
    } else {
        b
    };
    let coarse_a = resample(a, uniform_fractions(ALIGN_SAMPLES, true));
    let coarse_b = resample(b, uniform_fractions(ALIGN_SAMPLES, true));
    let mut best = (f32::MAX, 0);
    for shift in 0..ALIGN_SAMPLES {
        let cost: f32 = (0..ALIGN_SAMPLES)
            .map(|i| distance_sq(coarse_a[i], coarse_b[(i + shift) % ALIGN_SAMPLES]))
            .sum();
        if cost < best.0 {
            best = (cost, shift);
        }
    }
    let shift = best.1 as f32 / ALIGN_SAMPLES as f32;
    let mut fractions: Vec<f32> = uniform_fractions(samples, true).collect();
    fractions.extend(a.corners());
    fractions.extend(b.corners().into_iter().map(|c| (c - shift).rem_euclid(1.0)));
    fractions.sort_by(f32::total_cmp);
    fractions.dedup_by(|x, y| (*x - *y).abs() < 1e-5);
    MorphContour {
        from: resample(a, fractions.iter().copied()),
        to: resample(b, fractions.iter().map(|f| (f + shift).rem_euclid(1.0))),
        closed: true,
    }
}

fn pair_open(a: &Contour, b: &Contour, samples: usize) -> MorphContour {
    let mut fractions: Vec<f32> = uniform_fractions(samples, false).collect();
    let flipped = b.reversed();
    let forward = resample(b, fractions.iter().copied());
    let backward = resample(&flipped, fractions.iter().copied());
    let reference = resample(a, fractions.iter().copied());
    let b = if sum_distance(&reference, &backward) < sum_distance(&reference, &forward) {
        &flipped
    } else {
        b
    };
    fractions.extend(a.corners());
    fractions.extend(b.corners());
    fractions.sort_by(f32::total_cmp);
    fractions.dedup_by(|x, y| (*x - *y).abs() < 1e-5);
    MorphContour {
        from: resample(a, fractions.iter().copied()),
        to: resample(b, fractions.iter().copied()),
        closed: false,
    }
}

/// Turns one shape into another of any kind.
///
/// Contours are paired by size and position, points are matched along the
/// outline, and winding and the starting point are aligned so nothing has to
/// travel across the shape. Sharp corners of both shapes stay exact. A contour
/// with no partner grows from, or shrinks to, a point.
///
/// Every contour of three or more points counts as a closed shape; use
/// [`with_open_contours`](Self::with_open_contours) to morph lines.
#[derive(Debug, Clone, PartialEq)]
pub struct PathMorph {
    from: Path2D,
    to: Path2D,
    samples: usize,
    open: bool,
    contours: Vec<MorphContour>,
}

impl PathMorph {
    /// Prepares the morph from `from` to `to`.
    pub fn new(from: &Path2D, to: &Path2D) -> Self {
        let mut morph = Self {
            from: from.clone(),
            to: to.clone(),
            samples: DEFAULT_MORPH_POINTS,
            open: false,
            contours: Vec::new(),
        };
        morph.rebuild();
        morph
    }

    /// Points along each contour (default 128, between 8 and 4096).
    #[must_use]
    pub fn with_points(mut self, points: usize) -> Self {
        self.samples = points.clamp(8, 4096);
        self.rebuild();
        self
    }

    /// Keeps lines open instead of treating every contour as a closed shape.
    #[must_use]
    pub fn with_open_contours(mut self, open: bool) -> Self {
        self.open = open;
        self.rebuild();
        self
    }

    fn rebuild(&mut self) {
        let force = if self.open { None } else { Some(true) };
        let mut sources = contours_of(&self.from, force);
        let mut targets = contours_of(&self.to, force);
        let by_area = |a: &Contour, b: &Contour| {
            b.signed_area()
                .abs()
                .total_cmp(&a.signed_area().abs())
                .then(b.length().total_cmp(&a.length()))
        };
        sources.sort_by(by_area);
        targets.sort_by(by_area);
        let samples = self.samples;
        let pair = |a: &Contour, b: &Contour| {
            if a.closed && b.closed {
                pair_closed(a, b, samples)
            } else {
                pair_open(a, b, samples)
            }
        };
        let mut contours = Vec::with_capacity(sources.len().max(targets.len()));
        let mut free: Vec<Contour> = targets;
        for source in &sources {
            let centre = source.centroid();
            let nearest = free
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    distance_sq(a.centroid(), centre).total_cmp(&distance_sq(b.centroid(), centre))
                })
                .map(|(index, _)| index);
            match nearest {
                Some(index) => {
                    let target = free.remove(index);
                    contours.push(pair(source, &target));
                }
                None => contours.push(collapse(source, false, samples)),
            }
        }
        for target in &free {
            contours.push(collapse(target, true, samples));
        }
        self.contours = contours;
    }

    /// The shape at `t` (0 is the first shape, 1 the second). Values past the
    /// ends overshoot, for elastic and back curves.
    pub fn at(&self, t: f32) -> Path2D {
        let mut out = Path2D::new();
        self.write(t, &mut out);
        out
    }

    /// Writes the shape at `t` to `out`, keeping its memory.
    pub fn write(&self, t: f32, out: &mut Path2D) {
        let t = if t.is_nan() { 0.0 } else { t };
        if t == 0.0 {
            out.clone_from(&self.from);
            return;
        }
        if t == 1.0 {
            out.clone_from(&self.to);
            return;
        }
        out.clear();
        for contour in &self.contours {
            let mut points = contour
                .from
                .iter()
                .zip(&contour.to)
                .map(|(a, b)| lerp(*a, *b, t));
            let Some(first) = points.next() else {
                continue;
            };
            out.move_to(first[0], first[1]);
            for point in points {
                out.line_to(point[0], point[1]);
            }
            if contour.closed {
                out.close();
            }
        }
    }
}

/// Pairs `contour` with the point at its own centre, on the side given by
/// `grows`.
fn collapse(contour: &Contour, grows: bool, samples: usize) -> MorphContour {
    let closed = contour.closed;
    let shape: Vec<Point> = {
        let mut fractions: Vec<f32> = uniform_fractions(samples, closed).collect();
        fractions.extend(contour.corners());
        fractions.sort_by(f32::total_cmp);
        fractions.dedup_by(|x, y| (*x - *y).abs() < 1e-5);
        resample(contour, fractions.into_iter())
    };
    let centre = vec![contour.centroid(); shape.len()];
    let (from, to) = if grows {
        (centre, shape)
    } else {
        (shape, centre)
    };
    MorphContour { from, to, closed }
}
