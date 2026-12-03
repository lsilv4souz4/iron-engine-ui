//! Rendering of a parsed document into a [`VectorScene`]: transforms are
//! baked into the geometry (scene space), paints and clips are resolved.

use super::doc::{Kind, Node, Spread};
use super::values::{view_box_transform, ColorValue, Dash, Length, PaintValue, SvgViewBox};
use super::{SvgDocument, SvgRenderOptions};
use crate::layout::LayoutRect;
use crate::scene::vector::{MAX_DASH, MAX_STOPS};
use crate::scene::{
    Affine2, BlendMode, CanvasColor, GradientStop, LayerEffects, LineCap, LineJoin, Path2D,
    StrokeStyle, VectorDraw, VectorItem, VectorPaint, VectorScene,
};
use md3_icons::PathSegment;
use std::borrow::Cow;

/// Rendering stops descending after this many nested levels (`use`
/// expansion included), whatever the limits: bounds the native stack.
const RENDER_DEPTH_CAP: usize = 256;
/// Gradient `href` hops followed when resolving a gradient.
const GRADIENT_HOPS: usize = 32;
/// Circle quadrant cubic constant.
const KAPPA: f32 = 0.552_284_8;

/// A resolved paint (references are node indices).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    None,
    Color(ColorValue),
    Ref(usize, Option<ColorValue>),
}

/// Computed style: inherited properties plus the element's own opacity
/// and clip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Style {
    fill: Paint,
    fill_opacity: f32,
    fill_even_odd: bool,
    stroke: Paint,
    stroke_opacity: f32,
    stroke_width: Length,
    cap: LineCap,
    join: LineJoin,
    miter: f32,
    dash: Option<Dash>,
    dash_offset: Length,
    clip_even_odd: bool,
    visible: bool,
    color: CanvasColor,
    /// Not inherited.
    opacity: f32,
    /// Not inherited: `clipPath` node.
    clip_path: Option<usize>,
}

impl Style {
    fn initial(color: CanvasColor) -> Self {
        Self {
            fill: Paint::Color(ColorValue::Rgba(CanvasColor::rgba(0, 0, 0, 255))),
            fill_opacity: 1.0,
            fill_even_odd: false,
            stroke: Paint::None,
            stroke_opacity: 1.0,
            stroke_width: Length::user(1.0),
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter: 4.0,
            dash: None,
            dash_offset: Length::ZERO,
            clip_even_odd: false,
            visible: true,
            color,
            opacity: 1.0,
            clip_path: None,
        }
    }

    fn cascade(&self, node: &Node, doc: &SvgDocument) -> Self {
        let d = &node.decl;
        let paint = |v: &Option<PaintValue>, inherited: Paint| match v {
            None => inherited,
            Some(PaintValue::None) => Paint::None,
            Some(PaintValue::Color(c)) => Paint::Color(*c),
            Some(PaintValue::Url { id, fallback }) => {
                match id.as_ref().and_then(|id| doc.ids.get(id)) {
                    Some(&i) => Paint::Ref(i, *fallback),
                    None => fallback.map_or(Paint::None, Paint::Color),
                }
            }
        };
        Self {
            fill: paint(&d.fill, self.fill),
            fill_opacity: d.fill_opacity.unwrap_or(self.fill_opacity),
            fill_even_odd: d.fill_even_odd.unwrap_or(self.fill_even_odd),
            stroke: paint(&d.stroke, self.stroke),
            stroke_opacity: d.stroke_opacity.unwrap_or(self.stroke_opacity),
            stroke_width: d.stroke_width.unwrap_or(self.stroke_width),
            cap: d.line_cap.unwrap_or(self.cap),
            join: d.line_join.unwrap_or(self.join),
            miter: d.miter_limit.unwrap_or(self.miter),
            dash: d.dash.unwrap_or(self.dash),
            dash_offset: d.dash_offset.unwrap_or(self.dash_offset),
            clip_even_odd: d.clip_even_odd.unwrap_or(self.clip_even_odd),
            visible: d.visible.unwrap_or(self.visible),
            color: d.color.unwrap_or(self.color),
            opacity: d.opacity.unwrap_or(1.0),
            clip_path: d
                .clip_path
                .as_ref()
                .and_then(|c| c.as_ref())
                .and_then(|id| doc.ids.get(id))
                .copied(),
        }
    }

    fn resolve(&self, c: ColorValue) -> CanvasColor {
        match c {
            ColorValue::Rgba(c) => c,
            ColorValue::CurrentColor => self.color,
        }
    }
}

/// Coordinate system of an element's content.
#[derive(Debug, Clone, Copy)]
struct Frame {
    /// User space → scene.
    ctm: Affine2,
    /// Viewport size for percentages.
    vw: f32,
    vh: f32,
    style: Style,
}

impl Frame {
    fn diag(&self) -> f32 {
        ((self.vw * self.vw + self.vh * self.vh) * 0.5).sqrt()
    }
}

/// How a viewport clip was opened.
enum ViewportClip {
    Rect(Option<LayoutRect>),
    Path,
}

/// Result of resolving a `clip-path`.
enum Clip {
    None,
    Empty,
    Path(Path2D, bool),
}

fn axis_aligned(m: Affine2) -> bool {
    m.0[1].abs() < 1e-6 && m.0[2].abs() < 1e-6
}

fn stroke_scale(m: Affine2) -> f32 {
    let [a, b, c, d, _, _] = m.0;
    let s = (a * d - b * c).abs().sqrt();
    if s.is_finite() {
        s
    } else {
        0.0
    }
}

fn map_seg(s: PathSegment, m: Affine2) -> PathSegment {
    let p = |a: [f32; 2]| m.point(a[0], a[1]);
    match s {
        PathSegment::MoveTo(a) => PathSegment::MoveTo(p(a)),
        PathSegment::LineTo(a) => PathSegment::LineTo(p(a)),
        PathSegment::QuadTo(c, a) => PathSegment::QuadTo(p(c), p(a)),
        PathSegment::CubicTo(c1, c2, a) => PathSegment::CubicTo(p(c1), p(c2), p(a)),
        PathSegment::Close => PathSegment::Close,
    }
}

/// Bounds `[min x, min y, max x, max y]`.
type Bounds = [f32; 4];

fn grow(b: &mut Option<Bounds>, x: f32, y: f32) {
    if !(x.is_finite() && y.is_finite()) {
        return;
    }
    *b = Some(match *b {
        None => [x, y, x, y],
        Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
    });
}

fn union(a: Option<Bounds>, b: Option<Bounds>) -> Option<Bounds> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (a, None) => a,
        (None, b) => b,
    }
}

/// Parameters in `(0, 1)` where `a t² + b t + c = 0`.
fn roots01(a: f32, b: f32, c: f32) -> [Option<f32>; 2] {
    let inside = |t: f32| (t > 0.0 && t < 1.0 && t.is_finite()).then_some(t);
    if a.abs() < 1e-12 {
        if b.abs() < 1e-12 {
            return [None, None];
        }
        return [inside(-c / b), None];
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return [None, None];
    }
    let s = disc.sqrt();
    [inside((-b + s) / (2.0 * a)), inside((-b - s) / (2.0 * a))]
}

/// Exact bounds of the segments after `m` (curve extrema included).
fn seg_bounds(segs: &[PathSegment], m: Affine2) -> Option<Bounds> {
    let mut b = None;
    let mut cur = [0.0f32, 0.0];
    let mut start = cur;
    for s in segs {
        match map_seg(*s, m) {
            PathSegment::MoveTo(a) => {
                grow(&mut b, a[0], a[1]);
                cur = a;
                start = a;
            }
            PathSegment::LineTo(a) => {
                grow(&mut b, cur[0], cur[1]);
                grow(&mut b, a[0], a[1]);
                cur = a;
            }
            PathSegment::QuadTo(c, a) => {
                grow(&mut b, cur[0], cur[1]);
                grow(&mut b, a[0], a[1]);
                for k in 0..2 {
                    let (p0, p1, p2) = (axis(cur, k), axis(c, k), axis(a, k));
                    let den = p0 - 2.0 * p1 + p2;
                    if den.abs() > 1e-12 {
                        let t = (p0 - p1) / den;
                        if t > 0.0 && t < 1.0 {
                            let (x, y) = quad_at(cur, c, a, t);
                            grow(&mut b, x, y);
                        }
                    }
                }
                cur = a;
            }
            PathSegment::CubicTo(c1, c2, a) => {
                grow(&mut b, cur[0], cur[1]);
                grow(&mut b, a[0], a[1]);
                for k in 0..2 {
                    let (p0, p1, p2, p3) = (axis(cur, k), axis(c1, k), axis(c2, k), axis(a, k));
                    let qa = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
                    let qb = 2.0 * (p0 - 2.0 * p1 + p2);
                    let qc = p1 - p0;
                    for t in roots01(qa, qb, qc).into_iter().flatten() {
                        let (x, y) = cubic_at(cur, c1, c2, a, t);
                        grow(&mut b, x, y);
                    }
                }
                cur = a;
            }
            PathSegment::Close => cur = start,
        }
    }
    b
}

fn axis(p: [f32; 2], k: usize) -> f32 {
    if k == 0 {
        p[0]
    } else {
        p[1]
    }
}

fn quad_at(p0: [f32; 2], c: [f32; 2], p: [f32; 2], t: f32) -> (f32, f32) {
    let m = 1.0 - t;
    (
        m * m * p0[0] + 2.0 * m * t * c[0] + t * t * p[0],
        m * m * p0[1] + 2.0 * m * t * c[1] + t * t * p[1],
    )
}

fn cubic_at(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p: [f32; 2], t: f32) -> (f32, f32) {
    let m = 1.0 - t;
    let (a, b, c, d) = (m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t);
    (
        a * p0[0] + b * c1[0] + c * c2[0] + d * p[0],
        a * p0[1] + b * c1[1] + c * c2[1] + d * p[1],
    )
}

/// Flattens the segments after `m` into a scene-space path, spending at
/// most `budget` points (`None` if it runs out or a point is not finite).
fn flatten(segs: &[PathSegment], m: Affine2, budget: &mut usize) -> Option<Path2D> {
    let mut p = Path2D::new();
    let mut start: Option<[f32; 2]> = None;
    let mut open = false;
    for s in segs {
        match map_seg(*s, m) {
            PathSegment::MoveTo(a) => {
                p.move_to(a[0], a[1]);
                start = Some(a);
                open = true;
            }
            PathSegment::Close => {
                if open {
                    p.close();
                    open = false;
                }
            }
            seg => {
                if !open {
                    let st = start.unwrap_or_else(|| m.point(0.0, 0.0));
                    p.move_to(st[0], st[1]);
                    start = Some(st);
                    open = true;
                }
                match seg {
                    PathSegment::LineTo(a) => {
                        p.line_to(a[0], a[1]);
                    }
                    PathSegment::QuadTo(c, a) => {
                        p.quad_to(c[0], c[1], a[0], a[1]);
                    }
                    PathSegment::CubicTo(c1, c2, a) => {
                        p.cubic_to(c1[0], c1[1], c2[0], c2[1], a[0], a[1]);
                    }
                    PathSegment::MoveTo(_) | PathSegment::Close => {}
                }
            }
        }
        if p.len() > *budget {
            // Only this shape is skipped; smaller ones after it still fit.
            return None;
        }
    }
    if !p
        .points()
        .iter()
        .all(|q| q.0.is_finite() && q.1.is_finite())
    {
        return None;
    }
    *budget -= p.len();
    Some(p)
}

fn ellipse_segments(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<PathSegment> {
    let (kx, ky) = (KAPPA * rx, KAPPA * ry);
    vec![
        PathSegment::MoveTo([cx + rx, cy]),
        PathSegment::CubicTo([cx + rx, cy + ky], [cx + kx, cy + ry], [cx, cy + ry]),
        PathSegment::CubicTo([cx - kx, cy + ry], [cx - rx, cy + ky], [cx - rx, cy]),
        PathSegment::CubicTo([cx - rx, cy - ky], [cx - kx, cy - ry], [cx, cy - ry]),
        PathSegment::CubicTo([cx + kx, cy - ry], [cx + rx, cy - ky], [cx + rx, cy]),
        PathSegment::Close,
    ]
}

fn rect_segments(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Vec<PathSegment> {
    if rx <= 0.0 || ry <= 0.0 {
        return vec![
            PathSegment::MoveTo([x, y]),
            PathSegment::LineTo([x + w, y]),
            PathSegment::LineTo([x + w, y + h]),
            PathSegment::LineTo([x, y + h]),
            PathSegment::Close,
        ];
    }
    let (kx, ky) = (KAPPA * rx, KAPPA * ry);
    let (r, b) = (x + w, y + h);
    vec![
        PathSegment::MoveTo([x + rx, y]),
        PathSegment::LineTo([r - rx, y]),
        PathSegment::CubicTo([r - rx + kx, y], [r, y + ry - ky], [r, y + ry]),
        PathSegment::LineTo([r, b - ry]),
        PathSegment::CubicTo([r, b - ry + ky], [r - rx + kx, b], [r - rx, b]),
        PathSegment::LineTo([x + rx, b]),
        PathSegment::CubicTo([x + rx - kx, b], [x, b - ry + ky], [x, b - ry]),
        PathSegment::LineTo([x, y + ry]),
        PathSegment::CubicTo([x, y + ry - ky], [x + rx - kx, y], [x + rx, y]),
        PathSegment::Close,
    ]
}

/// User-space geometry of a shape element.
fn shape_segments<'n>(node: &'n Node, f: &Frame) -> Option<Cow<'n, [PathSegment]>> {
    let g = &node.geom;
    let hx = |l: Option<Length>| l.map_or(0.0, |l| l.resolve(f.vw));
    let vy = |l: Option<Length>| l.map_or(0.0, |l| l.resolve(f.vh));
    let pos = |v: f32| (v.is_finite() && v > 0.0).then_some(v);
    Some(match node.kind {
        Kind::Path | Kind::Polyline | Kind::Polygon => Cow::Borrowed(node.segments.as_slice()),
        Kind::Rect => {
            let (x, y) = (hx(g.x), vy(g.y));
            let w = pos(hx(g.width))?;
            let h = pos(vy(g.height))?;
            let rx = g.rx.filter(|l| l.v >= 0.0).map(|l| l.resolve(f.vw));
            let ry = g.ry.filter(|l| l.v >= 0.0).map(|l| l.resolve(f.vh));
            let (rx, ry) = match (rx, ry) {
                (Some(rx), Some(ry)) => (rx, ry),
                (Some(r), None) | (None, Some(r)) => (r, r),
                (None, None) => (0.0, 0.0),
            };
            Cow::Owned(rect_segments(x, y, w, h, rx.min(w / 2.0), ry.min(h / 2.0)))
        }
        Kind::Circle => {
            let r = pos(g.r.map_or(0.0, |l| l.resolve(f.diag())))?;
            Cow::Owned(ellipse_segments(hx(g.cx), vy(g.cy), r, r))
        }
        Kind::Ellipse => {
            let rx = g.rx.filter(|l| l.v >= 0.0).map(|l| l.resolve(f.vw));
            let ry = g.ry.filter(|l| l.v >= 0.0).map(|l| l.resolve(f.vh));
            let (rx, ry) = match (rx, ry) {
                (Some(rx), Some(ry)) => (rx, ry),
                (Some(r), None) | (None, Some(r)) => (r, r),
                (None, None) => return None,
            };
            Cow::Owned(ellipse_segments(hx(g.cx), vy(g.cy), pos(rx)?, pos(ry)?))
        }
        Kind::Line => Cow::Owned(vec![
            PathSegment::MoveTo([hx(g.x1), vy(g.y1)]),
            PathSegment::LineTo([hx(g.x2), vy(g.y2)]),
        ]),
        _ => return None,
    })
}

/// Box matrix of `objectBoundingBox` units (`None` for an empty box).
fn bbox_matrix(b: Bounds) -> Option<Affine2> {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    (w > 0.0 && h > 0.0).then_some(Affine2([w, 0.0, 0.0, h, b[0], b[1]]))
}

/// Outcome of resolving a gradient reference.
enum Gradient {
    /// The reference is not a gradient: use the fallback.
    Fallback,
    /// Paints nothing.
    Nothing,
    Paint(VectorPaint),
}

/// Attributes of a gradient after `href` inheritance.
#[derive(Default)]
struct GradientAttrs {
    units_obb: Option<bool>,
    transform: Option<Affine2>,
    spread: Option<Spread>,
    x1: Option<Length>,
    y1: Option<Length>,
    x2: Option<Length>,
    y2: Option<Length>,
    cx: Option<Length>,
    cy: Option<Length>,
    r: Option<Length>,
    stops: Option<usize>,
}

/// Picks `MAX_STOPS` stops spread over a longer list.
fn resample(stops: Vec<GradientStop>) -> Vec<GradientStop> {
    let n = stops.len();
    if n <= MAX_STOPS {
        return stops;
    }
    (0..MAX_STOPS)
        .filter_map(|k| {
            let i = (k * (n - 1) + (MAX_STOPS - 1) / 2) / (MAX_STOPS - 1);
            stops.get(i).copied()
        })
        .collect()
}

/// Repeats one period of stops over `[n0, n1)` periods (reflect or
/// repeat); `None` when it needs more than `MAX_STOPS` stops.
fn spread_stops(
    stops: &[GradientStop],
    spread: Spread,
    n0: f32,
    n1: f32,
) -> Option<Vec<GradientStop>> {
    let first = *stops.first()?;
    let last = *stops.last()?;
    let mut period = Vec::with_capacity(stops.len() + 2);
    if first.offset > 0.0 {
        period.push(GradientStop::new(0.0, first.color));
    }
    period.extend_from_slice(stops);
    if last.offset < 1.0 {
        period.push(GradientStop::new(1.0, last.color));
    }
    let periods = n1 - n0;
    if !(periods.is_finite() && periods >= 1.0 && periods <= MAX_STOPS as f32) {
        return None;
    }
    let count = periods as usize;
    let needed = match spread {
        Spread::Repeat => count * period.len(),
        _ => count * (period.len() - 1) + 1,
    };
    if needed > MAX_STOPS {
        return None;
    }
    let mut out = Vec::with_capacity(needed);
    for k in 0..count {
        let abs = n0 as i64 + k as i64;
        let reversed = spread == Spread::Reflect && abs.rem_euclid(2) == 1;
        let items: Vec<GradientStop> = if reversed {
            period
                .iter()
                .rev()
                .map(|s| GradientStop::new(1.0 - s.offset, s.color))
                .collect()
        } else {
            period.clone()
        };
        let skip = usize::from(spread == Spread::Reflect && k > 0);
        for s in items.into_iter().skip(skip) {
            out.push(GradientStop::new((k as f32 + s.offset) / periods, s.color));
        }
    }
    Some(out)
}

struct Renderer<'a> {
    doc: &'a SvgDocument,
    scene: &'a mut VectorScene,
    current_color: CanvasColor,
    /// Root box size.
    box_w: f32,
    box_h: f32,
    points_left: usize,
    elements_left: usize,
    clip_rect: Option<LayoutRect>,
}

/// Entry point of [`SvgDocument::render_into`].
pub(super) fn render(
    doc: &SvgDocument,
    scene: &mut VectorScene,
    transform: Affine2,
    width: f32,
    height: f32,
    options: &SvgRenderOptions,
) {
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
        || !transform.0.iter().all(|v| v.is_finite())
    {
        return;
    }
    let mut r = Renderer {
        doc,
        scene,
        current_color: options.current_color,
        box_w: width,
        box_h: height,
        points_left: doc.limits.max_render_points,
        elements_left: doc
            .limits
            .max_expanded_elements
            .saturating_add(doc.limits.max_elements),
        clip_rect: None,
    };
    let frame = Frame {
        ctm: transform,
        vw: width,
        vh: height,
        style: Style::initial(options.current_color),
    };
    r.element(0, &frame, 0, None);
}

impl Renderer<'_> {
    fn node(&self, i: usize) -> Option<&Node> {
        self.doc.nodes.get(i)
    }

    fn emit(&mut self, item: VectorItem) {
        let mut d = VectorDraw::new(item);
        d.clip = self.clip_rect;
        self.scene.push(d);
    }

    fn push_viewport(&mut self, rect: LayoutRect, ctm: Affine2) -> ViewportClip {
        if axis_aligned(ctm) {
            let r = ctm.bounds(rect);
            let next = match self.clip_rect {
                Some(c) => c.intersect(r),
                None => r,
            };
            ViewportClip::Rect(self.clip_rect.replace(next))
        } else {
            let mut path = Path2D::new();
            let corners = [
                (rect.x, rect.y),
                (rect.x + rect.width, rect.y),
                (rect.x + rect.width, rect.y + rect.height),
                (rect.x, rect.y + rect.height),
            ];
            for (k, (x, y)) in corners.into_iter().enumerate() {
                let p = ctm.point(x, y);
                if k == 0 {
                    path.move_to(p[0], p[1]);
                } else {
                    path.line_to(p[0], p[1]);
                }
            }
            path.close();
            self.emit(VectorItem::PushClip {
                path,
                even_odd: false,
            });
            ViewportClip::Path
        }
    }

    fn pop_viewport(&mut self, clip: ViewportClip) {
        match clip {
            ViewportClip::Rect(prev) => self.clip_rect = prev,
            ViewportClip::Path => self.emit(VectorItem::PopClip),
        }
    }

    /// Renders element `i` in the coordinate system `parent`. `size` is the
    /// `width`/`height` of a `use` that instantiates a `svg` or `symbol`.
    fn element(
        &mut self,
        i: usize,
        parent: &Frame,
        depth: usize,
        size: Option<(Option<Length>, Option<Length>)>,
    ) {
        if depth > RENDER_DEPTH_CAP || self.elements_left == 0 {
            return;
        }
        self.elements_left -= 1;
        let doc = self.doc;
        let Some(node) = doc.nodes.get(i) else {
            return;
        };
        match node.kind {
            Kind::Defs | Kind::LinearGradient | Kind::RadialGradient | Kind::Stop => return,
            Kind::ClipPath => return,
            Kind::Symbol if size.is_none() => return,
            _ => {}
        }
        if node.decl.display_none {
            return;
        }
        let style = parent.style.cascade(node, doc);
        if style.opacity <= 0.0 {
            return;
        }
        let ctm = node.transform.map_or(parent.ctm, |t| t.then(parent.ctm));
        if !ctm.0.iter().all(|v| v.is_finite()) {
            return;
        }
        let frame = Frame {
            ctm,
            vw: parent.vw,
            vh: parent.vh,
            style,
        };
        let clip = match style.clip_path {
            Some(c) => self.clip_for(c, i, &frame),
            None => Clip::None,
        };
        if matches!(clip, Clip::Empty) {
            return;
        }
        let shape = node.kind.is_shape();
        let layer = style.opacity < 1.0
            && (!shape || (self.paints(style.fill) && self.paints(style.stroke)));
        let clipped = matches!(clip, Clip::Path(..));
        if let Clip::Path(path, even_odd) = clip {
            self.emit(VectorItem::PushClip { path, even_odd });
        }
        if layer {
            self.emit(VectorItem::PushLayer(Box::new(LayerEffects::group(
                style.opacity,
                BlendMode::SrcOver,
                Vec::new(),
            ))));
        }
        let fold = if layer { 1.0 } else { style.opacity };
        match node.kind {
            Kind::Svg | Kind::Symbol => self.viewport(i, node, &frame, depth, size),
            Kind::G => {
                for &c in &node.children {
                    self.element(c, &frame, depth + 1, None);
                }
            }
            Kind::Switch => {
                let first = node.children.iter().copied().find(|&c| {
                    self.node(c).is_some_and(|n| {
                        !n.decl.display_none
                            && (n.kind.is_shape()
                                || matches!(n.kind, Kind::G | Kind::Svg | Kind::Use | Kind::Switch))
                    })
                });
                if let Some(c) = first {
                    self.element(c, &frame, depth + 1, None);
                }
            }
            Kind::Use => self.use_element(node, &frame, depth),
            _ if shape => self.shape(node, &frame, fold),
            _ => {}
        }
        if layer {
            self.emit(VectorItem::PopLayer);
        }
        if clipped {
            self.emit(VectorItem::PopClip);
        }
    }

    /// The paint can draw something (cheap check, before gradients).
    fn paints(&self, p: Paint) -> bool {
        !matches!(p, Paint::None)
    }

    /// `svg` (root or nested) and instantiated `symbol`: new viewport.
    fn viewport(
        &mut self,
        i: usize,
        node: &Node,
        frame: &Frame,
        depth: usize,
        size: Option<(Option<Length>, Option<Length>)>,
    ) {
        let g = &node.geom;
        let (use_w, use_h) = size.unwrap_or((None, None));
        let (x, y, w, h) = if i == 0 {
            (0.0, 0.0, self.box_w, self.box_h)
        } else {
            let full = Length::percent(100.0);
            let x = g.x.map_or(0.0, |l| l.resolve(frame.vw));
            let y = g.y.map_or(0.0, |l| l.resolve(frame.vh));
            let w = use_w.or(g.width).unwrap_or(full).resolve(frame.vw);
            let h = use_h.or(g.height).unwrap_or(full).resolve(frame.vh);
            (x, y, w, h)
        };
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return;
        }
        let implicit = if i == 0 && node.view_box.is_none() {
            let abs = |l: Option<Length>| {
                l.filter(|l| l.unit == super::values::Unit::User && l.v > 0.0)
                    .map(|l| l.v)
            };
            match (abs(g.width), abs(g.height)) {
                (Some(width), Some(height)) => Some(SvgViewBox {
                    x: 0.0,
                    y: 0.0,
                    width,
                    height,
                }),
                _ => None,
            }
        } else {
            None
        };
        let (content, vw, vh) = match node.view_box.or(implicit) {
            Some(vb) if vb.width > 0.0 && vb.height > 0.0 => (
                view_box_transform(vb, node.aspect, (x, y, w, h)),
                vb.width,
                vb.height,
            ),
            Some(_) => return,
            None => (Affine2::translation(x, y), w, h),
        };
        let clip = self.push_viewport(LayoutRect::new(x, y, w, h), frame.ctm);
        let inner = Frame {
            ctm: content.then(frame.ctm),
            vw,
            vh,
            style: frame.style,
        };
        for &c in &node.children {
            self.element(c, &inner, depth + 1, None);
        }
        self.pop_viewport(clip);
    }

    fn use_element(&mut self, node: &Node, frame: &Frame, depth: usize) {
        let Some(&target) = node.href.as_ref().and_then(|h| self.doc.ids.get(h)) else {
            return;
        };
        let g = &node.geom;
        let x = g.x.map_or(0.0, |l| l.resolve(frame.vw));
        let y = g.y.map_or(0.0, |l| l.resolve(frame.vh));
        let inner = Frame {
            ctm: Affine2::translation(x, y).then(frame.ctm),
            ..*frame
        };
        let size = match self.node(target).map(|n| n.kind) {
            Some(Kind::Svg | Kind::Symbol) => Some((g.width, g.height)),
            _ => None,
        };
        self.element(target, &inner, depth + 1, size);
    }

    fn shape(&mut self, node: &Node, frame: &Frame, fold: f32) {
        let style = frame.style;
        if !style.visible {
            return;
        }
        let Some(segs) = shape_segments(node, frame) else {
            return;
        };
        if segs.is_empty() {
            return;
        }
        let Some(path) = flatten(&segs, frame.ctm, &mut self.points_left) else {
            return;
        };
        if path.is_empty() {
            return;
        }
        let mut out = None;
        for p in path.points() {
            grow(&mut out, p.0, p.1);
        }
        let Some(out) = out else {
            return;
        };
        let user_bounds = || seg_bounds(&segs, Affine2::IDENTITY);
        // A `line` has no interior.
        let fill_paint = if node.kind == Kind::Line {
            Paint::None
        } else {
            style.fill
        };
        let fill = self.paint(
            fill_paint,
            style.fill_opacity * fold,
            &style,
            &user_bounds,
            frame,
            out,
        );
        let sw = style.stroke_width.resolve(frame.diag());
        let k = stroke_scale(frame.ctm);
        let stroke = if sw > 0.0 && k > 0.0 && sw.is_finite() {
            let half = sw * k * 0.5;
            let grown = [out[0] - half, out[1] - half, out[2] + half, out[3] + half];
            self.paint(
                style.stroke,
                style.stroke_opacity * fold,
                &style,
                &user_bounds,
                frame,
                grown,
            )
        } else {
            None
        };
        match (fill, stroke) {
            (Some(paint), None) => self.emit_fill(path, paint, style.fill_even_odd),
            (Some(paint), Some(stroke)) => {
                self.emit_fill(path.clone(), paint, style.fill_even_odd);
                self.emit_stroke(path, stroke, &style, sw, k, frame);
            }
            (None, Some(stroke)) => self.emit_stroke(path, stroke, &style, sw, k, frame),
            (None, None) => {}
        }
    }

    fn emit_fill(&mut self, path: Path2D, paint: VectorPaint, even_odd: bool) {
        self.emit(if even_odd {
            VectorItem::FillEvenOdd { path, paint }
        } else {
            VectorItem::Fill { path, paint }
        });
    }

    fn emit_stroke(
        &mut self,
        path: Path2D,
        paint: VectorPaint,
        style: &Style,
        width: f32,
        k: f32,
        frame: &Frame,
    ) {
        let diag = frame.diag();
        let dash: Vec<f32> = style
            .dash
            .map(|d| {
                d.values
                    .iter()
                    .take(d.len.min(MAX_DASH))
                    .map(|l| l.resolve(diag) * k)
                    .collect()
            })
            .unwrap_or_default();
        let s = StrokeStyle::new(width * k)
            .with_cap(style.cap)
            .with_join(style.join)
            .with_miter_limit(style.miter)
            .with_dash(dash, style.dash_offset.resolve(diag) * k);
        self.emit(VectorItem::Stroke {
            path,
            style: s,
            paint,
        });
    }

    /// Resolves a paint for a shape whose scene bounds are `out`.
    fn paint(
        &self,
        p: Paint,
        alpha: f32,
        style: &Style,
        user_bounds: &dyn Fn() -> Option<Bounds>,
        frame: &Frame,
        out: Bounds,
    ) -> Option<VectorPaint> {
        let solid = |c: ColorValue| {
            let c = style.resolve(c).with_alpha(alpha);
            (c.a > 0).then_some(VectorPaint::Solid(c))
        };
        match p {
            Paint::None => None,
            Paint::Color(c) => solid(c),
            Paint::Ref(g, fallback) => {
                match self.gradient(g, alpha, style, user_bounds, frame, out) {
                    Gradient::Paint(p) => Some(p),
                    Gradient::Nothing => None,
                    Gradient::Fallback => fallback.and_then(solid),
                }
            }
        }
    }

    fn gradient_attrs(&self, start: usize) -> Option<(bool, GradientAttrs)> {
        let first = self.node(start)?;
        if !first.kind.is_gradient() {
            return None;
        }
        let radial = first.kind == Kind::RadialGradient;
        let mut a = GradientAttrs::default();
        let mut cur = Some(start);
        for _ in 0..GRADIENT_HOPS {
            let Some(n) = cur
                .and_then(|c| self.node(c))
                .filter(|n| n.kind.is_gradient())
            else {
                break;
            };
            let g = &n.geom;
            a.units_obb = a.units_obb.or(n.units_obb);
            a.transform = a.transform.or(n.gradient_transform);
            a.spread = a.spread.or(n.spread);
            a.x1 = a.x1.or(g.x1);
            a.y1 = a.y1.or(g.y1);
            a.x2 = a.x2.or(g.x2);
            a.y2 = a.y2.or(g.y2);
            a.cx = a.cx.or(g.cx);
            a.cy = a.cy.or(g.cy);
            a.r = a.r.or(g.r);
            if a.stops.is_none()
                && n.children
                    .iter()
                    .any(|&c| self.node(c).is_some_and(|s| s.kind == Kind::Stop))
            {
                a.stops = cur;
            }
            cur = n.href.as_ref().and_then(|h| self.doc.ids.get(h)).copied();
        }
        Some((radial, a))
    }

    fn stops(&self, holder: Option<usize>, alpha: f32, style: &Style) -> Vec<GradientStop> {
        let Some(n) = holder.and_then(|h| self.node(h)) else {
            return Vec::new();
        };
        let mut last = 0.0f32;
        let mut out = Vec::new();
        for &c in &n.children {
            let Some(s) = self.node(c).filter(|s| s.kind == Kind::Stop) else {
                continue;
            };
            let offset = s.offset.unwrap_or(0.0).max(last);
            last = offset;
            let color = match s.decl.stop_color {
                None => CanvasColor::rgba(0, 0, 0, 255),
                Some(ColorValue::Rgba(c)) => c,
                Some(ColorValue::CurrentColor) => s.decl.color.unwrap_or(style.color),
            };
            let a = s.decl.stop_opacity.unwrap_or(1.0) * alpha;
            out.push(GradientStop::new(offset, color.with_alpha(a)));
        }
        resample(out)
    }

    fn gradient(
        &self,
        g: usize,
        alpha: f32,
        style: &Style,
        user_bounds: &dyn Fn() -> Option<Bounds>,
        frame: &Frame,
        out: Bounds,
    ) -> Gradient {
        let Some((radial, a)) = self.gradient_attrs(g) else {
            return Gradient::Fallback;
        };
        let stops = self.stops(a.stops, alpha, style);
        let Some(last) = stops.last().copied() else {
            return Gradient::Nothing;
        };
        if stops.len() == 1 {
            return if last.color.a > 0 {
                Gradient::Paint(VectorPaint::Solid(last.color))
            } else {
                Gradient::Nothing
            };
        }
        let obb = a.units_obb.unwrap_or(true);
        let unit = if obb {
            let Some(m) = user_bounds().and_then(bbox_matrix) else {
                return Gradient::Nothing;
            };
            m
        } else {
            Affine2::IDENTITY
        };
        let m = a
            .transform
            .unwrap_or(Affine2::IDENTITY)
            .then(unit)
            .then(frame.ctm);
        let diag = frame.diag();
        let rx = |l: Option<Length>, d: f32| {
            let l = l.unwrap_or(Length::percent(d));
            if obb {
                l.fraction()
            } else {
                l.resolve(frame.vw)
            }
        };
        let ry = |l: Option<Length>, d: f32| {
            let l = l.unwrap_or(Length::percent(d));
            if obb {
                l.fraction()
            } else {
                l.resolve(frame.vh)
            }
        };
        let [ma, mb, mc, md, _, _] = m.0;
        let det = ma * md - mb * mc;
        let solid_last = || {
            if last.color.a > 0 {
                Gradient::Paint(VectorPaint::Solid(last.color))
            } else {
                Gradient::Nothing
            }
        };
        if !det.is_finite() || det.abs() < 1e-12 {
            return solid_last();
        }
        let spread = a.spread.unwrap_or(Spread::Pad);
        let corners = [
            (out[0], out[1]),
            (out[2], out[1]),
            (out[0], out[3]),
            (out[2], out[3]),
        ];
        if radial {
            let c = m.point(rx(a.cx, 50.0), ry(a.cy, 50.0));
            let r0 = a.r.unwrap_or(Length::percent(50.0));
            let r0 = if obb { r0.fraction() } else { r0.resolve(diag) };
            let radius = r0 * det.abs().sqrt();
            if !(radius.is_finite() && radius > 1e-6) {
                return solid_last();
            }
            let mut stops = stops;
            let mut radius = radius;
            if spread != Spread::Pad {
                let t1 = corners
                    .iter()
                    .map(|&(x, y)| ((x - c[0]).powi(2) + (y - c[1]).powi(2)).sqrt() / radius)
                    .fold(0.0f32, f32::max);
                if t1 > 1.0 {
                    let n1 = t1.ceil();
                    if let Some(s) = spread_stops(&stops, spread, 0.0, n1) {
                        stops = s;
                        radius *= n1;
                    }
                }
            }
            return Gradient::Paint(VectorPaint::Radial {
                center: (c[0], c[1]),
                radius,
                stops,
            });
        }
        let p1 = (rx(a.x1, 0.0), ry(a.y1, 0.0));
        let p2 = (rx(a.x2, 100.0), ry(a.y2, 0.0));
        let (dx, dy) = (p2.0 - p1.0, p2.1 - p1.1);
        let dd = dx * dx + dy * dy;
        if !(dd.is_finite() && dd > 1e-12) {
            return solid_last();
        }
        // t(p) = (L⁻¹(p − M p1))·d/|d|² = (p − M p1)·g with g = L⁻ᵀ d / |d|².
        let gx = (md * dx - mb * dy) / det / dd;
        let gy = (-mc * dx + ma * dy) / det / dd;
        let gg = gx * gx + gy * gy;
        if !(gg.is_finite() && gg > 1e-20) {
            return solid_last();
        }
        let from = m.point(p1.0, p1.1);
        let dir = (gx / gg, gy / gg);
        let mut stops = stops;
        let (mut n0, mut n1) = (0.0f32, 1.0f32);
        if spread != Spread::Pad {
            let ts = corners.map(|(x, y)| (x - from[0]) * gx + (y - from[1]) * gy);
            let t0 = ts.iter().copied().fold(f32::INFINITY, f32::min);
            let t1 = ts.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if t0 < 0.0 || t1 > 1.0 {
                let (f0, f1) = (t0.floor(), t1.ceil());
                if let Some(s) = spread_stops(&stops, spread, f0, f1) {
                    stops = s;
                    (n0, n1) = (f0, f1);
                }
            }
        }
        let at = |t: f32| (from[0] + dir.0 * t, from[1] + dir.1 * t);
        Gradient::Paint(VectorPaint::Linear {
            from: at(n0),
            to: at(n1),
            stops,
        })
    }

    /// Resolves `clip-path` for element `elem` in `frame`.
    fn clip_for(&mut self, clip: usize, elem: usize, frame: &Frame) -> Clip {
        let doc = self.doc;
        let Some(node) = doc.nodes.get(clip).filter(|n| n.kind == Kind::ClipPath) else {
            return Clip::None;
        };
        // Every element with a clip rebuilds it: the work is charged to the
        // element budget, so many clipped elements sharing a big clip cannot
        // hang the render (each clip child and each bounds step costs one).
        let unit = if node.units_obb == Some(true) {
            let allowed = self.elements_left.min(4096);
            let mut budget = allowed;
            let bounds = self.bounds_of(elem, Affine2::IDENTITY, frame, 0, &mut budget);
            self.elements_left -= allowed - budget;
            match bounds.and_then(bbox_matrix) {
                Some(m) => m,
                None => return Clip::Empty,
            }
        } else {
            Affine2::IDENTITY
        };
        let base = node
            .transform
            .unwrap_or(Affine2::IDENTITY)
            .then(unit)
            .then(frame.ctm);
        let style = Style::initial(self.current_color).cascade(node, doc);
        let mut path = Path2D::new();
        let mut all_even_odd = true;
        for &c in &node.children {
            if self.elements_left == 0 {
                return Clip::Empty;
            }
            self.elements_left -= 1;
            let Some(child) = doc.nodes.get(c) else {
                continue;
            };
            if child.decl.display_none {
                continue;
            }
            let child_style = style.cascade(child, doc);
            let m = child.transform.map_or(base, |t| t.then(base));
            let (shape, shape_style, m) = match child.kind {
                k if k.is_shape() => (child, child_style, m),
                Kind::Use => {
                    let Some(t) = child
                        .href
                        .as_ref()
                        .and_then(|h| doc.ids.get(h))
                        .and_then(|&t| doc.nodes.get(t))
                        .filter(|t| t.kind.is_shape() && !t.decl.display_none)
                    else {
                        continue;
                    };
                    let g = &child.geom;
                    let x = g.x.map_or(0.0, |l| l.resolve(frame.vw));
                    let y = g.y.map_or(0.0, |l| l.resolve(frame.vh));
                    let m = Affine2::translation(x, y).then(m);
                    let m = t.transform.map_or(m, |tt| tt.then(m));
                    (t, child_style.cascade(t, doc), m)
                }
                _ => continue,
            };
            if !shape_style.visible {
                continue;
            }
            let f = Frame {
                ctm: m,
                vw: frame.vw,
                vh: frame.vh,
                style: shape_style,
            };
            let Some(segs) = shape_segments(shape, &f) else {
                continue;
            };
            if let Some(p) = flatten(&segs, m, &mut self.points_left) {
                path.extend_path(&p);
                all_even_odd &= shape_style.clip_even_odd;
            }
        }
        if path.is_empty() {
            Clip::Empty
        } else {
            Clip::Path(path, all_even_odd)
        }
    }

    /// Geometry bounds of element `i`'s content mapped by `m` (the
    /// element's own transform excluded), for `objectBoundingBox`.
    fn bounds_of(
        &self,
        i: usize,
        m: Affine2,
        frame: &Frame,
        depth: usize,
        budget: &mut usize,
    ) -> Option<Bounds> {
        if depth > RENDER_DEPTH_CAP || *budget == 0 {
            return None;
        }
        *budget -= 1;
        let node = self.node(i)?;
        if node.decl.display_none {
            return None;
        }
        match node.kind {
            k if k.is_shape() => {
                let segs = shape_segments(node, frame)?;
                seg_bounds(&segs, m)
            }
            Kind::G | Kind::Switch | Kind::Svg => {
                let mut b = None;
                for &c in &node.children {
                    let cm = self
                        .node(c)
                        .and_then(|n| n.transform)
                        .map_or(m, |t| t.then(m));
                    b = union(b, self.bounds_of(c, cm, frame, depth + 1, budget));
                }
                b
            }
            Kind::Use => {
                let t = *node.href.as_ref().and_then(|h| self.doc.ids.get(h))?;
                let g = &node.geom;
                let x = g.x.map_or(0.0, |l| l.resolve(frame.vw));
                let y = g.y.map_or(0.0, |l| l.resolve(frame.vh));
                let m = Affine2::translation(x, y).then(m);
                let m = self
                    .node(t)
                    .and_then(|n| n.transform)
                    .map_or(m, |tt| tt.then(m));
                self.bounds_of(t, m, frame, depth + 1, budget)
            }
            _ => None,
        }
    }
}
