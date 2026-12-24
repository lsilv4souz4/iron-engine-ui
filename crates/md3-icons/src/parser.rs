//! Lightweight, safe parser of SVG paths into 2D drawing commands.
//! Converts strings in the format "M 3 18 h 18 v -2 H 3 v 2 z" into segments
//! usable by GPU graphics renderers without external dependencies.
//!
//! Accepts the full grammar of the SVG 1.1/2 `d` attribute: commands
//! `M L H V C S Q T A Z` (absolute and relative), implicit repetition of
//! arguments (extra pairs after `M` become `L`), compact numbers
//! (`.5.5`, `1-2`, `1e-3`) and arc flags without a separator (`a1 1 0 00 1 1`).
//! `S`/`T` reflect the previous control point; arcs become cubics
//! (at most 90° each). A syntax error ends the parse and returns the
//! segments read up to that point, as browsers do.

/// Basic normalized 2D vector path command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathSegment {
    /// Moves the current point to the given coordinates.
    MoveTo([f32; 2]),
    /// Draws a straight line to the point.
    LineTo([f32; 2]),
    /// Quadratic curve with one control point and the destination.
    QuadTo([f32; 2], [f32; 2]),
    /// Cubic curve with two control points and the destination.
    CubicTo([f32; 2], [f32; 2], [f32; 2]),
    /// Closes the subpath back to the start point.
    Close,
}

/// Parser and generator of commands for MD3 24x24 SVG paths.
#[derive(Debug, Clone, Copy, Default)]
pub struct SvgPathParser;

/// Cursor over the bytes of the path.
struct Cursor<'a> {
    s: &'a str,
    i: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.i).copied()
    }
    fn skip_sep(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() || b == b',' {
                self.i += 1;
            } else {
                break;
            }
        }
    }
    /// Is there a number ahead (after separators)?
    fn at_number(&mut self) -> bool {
        self.skip_sep();
        matches!(self.peek(), Some(b'0'..=b'9' | b'+' | b'-' | b'.'))
    }
    fn digits(&mut self) -> bool {
        let start = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.i > start
    }
    fn number(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.i;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        let mut has_digit = self.digits();
        if self.peek() == Some(b'.') {
            self.i += 1;
            has_digit |= self.digits();
        }
        if !has_digit {
            self.i = start;
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mark = self.i;
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !self.digits() {
                self.i = mark;
            }
        }
        self.s.get(start..self.i)?.parse::<f32>().ok()
    }
    fn point(&mut self) -> Option<[f32; 2]> {
        let x = self.number()?;
        let y = self.number()?;
        Some([x, y])
    }
    /// Arc flag: a single `0` or `1`, with no separator required after it.
    fn flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let f = match self.peek()? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.i += 1;
        Some(f)
    }
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}
fn reflect(ctrl: [f32; 2], about: [f32; 2]) -> [f32; 2] {
    [2.0 * about[0] - ctrl[0], 2.0 * about[1] - ctrl[1]]
}

/// Converts an SVG elliptical arc (endpoint parameterization, SVG 1.1
/// appendix F.6) into cubics of at most 90° each.
#[allow(clippy::too_many_arguments)]
fn arc_to_cubics(
    out: &mut Vec<PathSegment>,
    from: [f32; 2],
    radii: [f32; 2],
    x_rot_deg: f32,
    large: bool,
    sweep: bool,
    to: [f32; 2],
) {
    let (x1, y1) = (f64::from(from[0]), f64::from(from[1]));
    let (x2, y2) = (f64::from(to[0]), f64::from(to[1]));
    let (mut rx, mut ry) = (f64::from(radii[0]).abs(), f64::from(radii[1]).abs());
    if (x1 == x2 && y1 == y2) || !rx.is_finite() || !ry.is_finite() {
        return;
    }
    if rx == 0.0 || ry == 0.0 {
        out.push(PathSegment::LineTo(to));
        return;
    }
    let phi = f64::from(x_rot_deg).to_radians();
    let (sin_p, cos_p) = phi.sin_cos();
    let dx = (x1 - x2) / 2.0;
    let dy = (y1 - y2) / 2.0;
    let x1p = cos_p * dx + sin_p * dy;
    let y1p = -sin_p * dx + cos_p * dy;
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut coef = if den == 0.0 {
        0.0
    } else {
        (num / den).max(0.0).sqrt()
    };
    if large == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cos_p * cxp - sin_p * cyp + (x1 + x2) / 2.0;
    let cy = sin_p * cxp + cos_p * cyp + (y1 + y2) / 2.0;
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if a.is_finite() {
            a
        } else {
            0.0
        }
    };
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta1 = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, vx, vy);
    let tau = std::f64::consts::TAU;
    if !sweep && delta > 0.0 {
        delta -= tau;
    } else if sweep && delta < 0.0 {
        delta += tau;
    }
    let n = (delta.abs() / (tau / 4.0)).ceil().clamp(1.0, 4.0);
    let step = delta / n;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |t: f64| {
        let (s, c) = t.sin_cos();
        let (ex, ey) = (rx * c, ry * s);
        (cos_p * ex - sin_p * ey + cx, sin_p * ex + cos_p * ey + cy)
    };
    let deriv = |t: f64| {
        let (s, c) = t.sin_cos();
        let (ex, ey) = (-rx * s, ry * c);
        (cos_p * ex - sin_p * ey, sin_p * ex + cos_p * ey)
    };
    let f = |x: f64, y: f64| [x as f32, y as f32];
    let mut t = theta1;
    // `n` is in 1..=4, so the conversion is exact.
    for seg in 0..(n as u32) {
        let t2 = t + step;
        let (p0x, p0y) = point(t);
        let (d0x, d0y) = deriv(t);
        let (p3x, p3y) = point(t2);
        let (d3x, d3y) = deriv(t2);
        let end = if seg + 1 == n as u32 { to } else { f(p3x, p3y) };
        out.push(PathSegment::CubicTo(
            f(p0x + k * d0x, p0y + k * d0y),
            f(p3x - k * d3x, p3y - k * d3y),
            end,
        ));
        t = t2;
    }
}

impl SvgPathParser {
    /// Parses a complete SVG `d` attribute (see the module doc).
    pub fn parse_to_segments(path_str: &str) -> Vec<PathSegment> {
        let mut segments = Vec::with_capacity(path_str.len() / 6 + 1);
        Self::parse_into(path_str, &mut segments);
        segments
    }

    /// Like [`Self::parse_to_segments`], but appends to an existing
    /// vector (reuses the allocation between icons).
    pub fn parse_into(path_str: &str, segments: &mut Vec<PathSegment>) {
        let mut c = Cursor { s: path_str, i: 0 };
        let mut cur = [0.0f32, 0.0f32];
        let mut start = cur;
        // Last cubic / quadratic control point (for S and T).
        let mut last_cubic: Option<[f32; 2]> = None;
        let mut last_quad: Option<[f32; 2]> = None;
        let mut cmd: Option<u8> = None;

        loop {
            c.skip_sep();
            let Some(b) = c.peek() else { break };
            let this = if b.is_ascii_alphabetic() {
                c.i += 1;
                b
            } else {
                // Implicit repetition: M becomes L, the others repeat.
                match cmd {
                    Some(b'M') => b'L',
                    Some(b'm') => b'l',
                    Some(b'Z' | b'z') | None => break,
                    Some(prev) => prev,
                }
            };
            let rel = this.is_ascii_lowercase();
            let base = if rel { cur } else { [0.0, 0.0] };
            let mut cubic_ctrl = None;
            let mut quad_ctrl = None;
            let ok = match this.to_ascii_uppercase() {
                b'M' => c.point().map(|p| {
                    cur = add(base, p);
                    start = cur;
                    segments.push(PathSegment::MoveTo(cur));
                }),
                b'L' => c.point().map(|p| {
                    cur = add(base, p);
                    segments.push(PathSegment::LineTo(cur));
                }),
                b'H' => c.number().map(|x| {
                    cur[0] = base[0] + x;
                    segments.push(PathSegment::LineTo(cur));
                }),
                b'V' => c.number().map(|y| {
                    cur[1] = base[1] + y;
                    segments.push(PathSegment::LineTo(cur));
                }),
                b'C' => (|| {
                    let c1 = add(base, c.point()?);
                    let c2 = add(base, c.point()?);
                    let p = add(base, c.point()?);
                    segments.push(PathSegment::CubicTo(c1, c2, p));
                    cubic_ctrl = Some(c2);
                    cur = p;
                    Some(())
                })(),
                b'S' => (|| {
                    let c2 = add(base, c.point()?);
                    let p = add(base, c.point()?);
                    let c1 = last_cubic.map_or(cur, |k| reflect(k, cur));
                    segments.push(PathSegment::CubicTo(c1, c2, p));
                    cubic_ctrl = Some(c2);
                    cur = p;
                    Some(())
                })(),
                b'Q' => (|| {
                    let q = add(base, c.point()?);
                    let p = add(base, c.point()?);
                    segments.push(PathSegment::QuadTo(q, p));
                    quad_ctrl = Some(q);
                    cur = p;
                    Some(())
                })(),
                b'T' => c.point().map(|p| {
                    let q = last_quad.map_or(cur, |k| reflect(k, cur));
                    let p = add(base, p);
                    segments.push(PathSegment::QuadTo(q, p));
                    quad_ctrl = Some(q);
                    cur = p;
                }),
                b'A' => (|| {
                    let rx = c.number()?;
                    let ry = c.number()?;
                    let rot = c.number()?;
                    let large = c.flag()?;
                    let sweep = c.flag()?;
                    let p = add(base, c.point()?);
                    arc_to_cubics(segments, cur, [rx, ry], rot, large, sweep, p);
                    cur = p;
                    Some(())
                })(),
                b'Z' => {
                    cur = start;
                    segments.push(PathSegment::Close);
                    Some(())
                }
                _ => None,
            };
            if ok.is_none() {
                break;
            }
            last_cubic = cubic_ctrl;
            last_quad = quad_ctrl;
            cmd = Some(this);
            if this.eq_ignore_ascii_case(&b'Z') && c.at_number() {
                // A number right after Z has no command: syntax error.
                break;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::{PathSegment as P, SvgPathParser};
    use crate::Md3IconPaths;

    fn parse(s: &str) -> Vec<P> {
        SvgPathParser::parse_to_segments(s)
    }
    fn end(seg: &P) -> Option<[f32; 2]> {
        match *seg {
            P::MoveTo(p) | P::LineTo(p) | P::QuadTo(_, p) | P::CubicTo(_, _, p) => Some(p),
            P::Close => None,
        }
    }

    #[test]
    fn simple_lines_unchanged() {
        assert_eq!(
            parse("M7 10l5 5 5-5z"),
            vec![
                P::MoveTo([7.0, 10.0]),
                P::LineTo([12.0, 15.0]),
                P::LineTo([17.0, 10.0]),
                P::Close
            ]
        );
    }

    #[test]
    fn implicit_lineto_after_move() {
        assert_eq!(
            parse("m1 1 2 2 3 3"),
            vec![
                P::MoveTo([1.0, 1.0]),
                P::LineTo([3.0, 3.0]),
                P::LineTo([6.0, 6.0])
            ]
        );
    }

    #[test]
    fn curves_are_parsed_not_dropped() {
        // Before the fix, C/c/s were ignored and the icon lost all its curves.
        assert_eq!(
            parse("M0 0C1 2 3 4 5 6s1 1 2 2"),
            vec![
                P::MoveTo([0.0, 0.0]),
                P::CubicTo([1.0, 2.0], [3.0, 4.0], [5.0, 6.0]),
                P::CubicTo([7.0, 8.0], [6.0, 7.0], [7.0, 8.0]),
            ]
        );
        assert_eq!(
            parse("M0 0Q1 1 2 0T4 0"),
            vec![
                P::MoveTo([0.0, 0.0]),
                P::QuadTo([1.0, 1.0], [2.0, 0.0]),
                P::QuadTo([3.0, -1.0], [4.0, 0.0]),
            ]
        );
    }

    #[test]
    fn compact_numbers_and_exponents() {
        assert_eq!(
            parse("M.5.5l1e1-2E-1"),
            vec![P::MoveTo([0.5, 0.5]), P::LineTo([10.5, 0.3])]
        );
    }

    #[test]
    fn arc_with_packed_flags_ends_on_target() {
        // Semicircle of radius 1, flags "01" with no separator.
        let segs = parse("M0 0a1 1 0 01 2 0");
        assert!(segs.len() >= 2);
        assert!(segs[1..].iter().all(|s| matches!(s, P::CubicTo(..))));
        assert_eq!(segs.last().and_then(end), Some([2.0, 0.0]));
        // The arc midpoint is at radius 1 from the center (1,0).
        if let P::CubicTo(_, _, mid) = segs[1] {
            let r = ((mid[0] - 1.0).powi(2) + mid[1].powi(2)).sqrt();
            assert!((r - 1.0).abs() < 1e-4, "{mid:?}");
        }
        // A zero radius becomes a line; equal endpoints draw nothing.
        assert_eq!(parse("M0 0A0 1 0 0 1 3 4")[1], P::LineTo([3.0, 4.0]));
        assert_eq!(parse("M1 1A1 1 0 0 1 1 1").len(), 1);
    }

    #[test]
    fn syntax_error_keeps_prefix() {
        assert_eq!(
            parse("M1 1L2 2X3 3"),
            vec![P::MoveTo([1.0, 1.0]), P::LineTo([2.0, 2.0])]
        );
        assert_eq!(parse("L"), vec![]);
    }

    #[test]
    fn every_bundled_icon_parses_completely() {
        for path in [
            Md3IconPaths::SEARCH,
            Md3IconPaths::MORE_VERT,
            Md3IconPaths::SETTINGS,
            Md3IconPaths::FAVORITE_BORDER,
            Md3IconPaths::SHARE,
            Md3IconPaths::EDIT,
            Md3IconPaths::REFRESH,
            Md3IconPaths::PALETTE,
            Md3IconPaths::DARK_MODE,
            Md3IconPaths::LIGHT_MODE,
        ] {
            let segs = parse(path);
            assert!(segs.iter().any(|s| matches!(s, P::CubicTo(..))), "{path}");
            assert_eq!(segs.last(), Some(&P::Close), "{path}");
            for s in &segs {
                if let Some(p) = end(s) {
                    assert!((-1.0..=25.0).contains(&p[0]), "{path}: {p:?}");
                    assert!((-1.0..=25.0).contains(&p[1]), "{path}: {p:?}");
                }
            }
        }
    }

    fn close(got: &[P], want: &[P]) {
        fn numbers(seg: &P) -> Vec<f32> {
            match *seg {
                P::MoveTo(a) | P::LineTo(a) => a.to_vec(),
                P::QuadTo(a, b) => [a, b].concat(),
                P::CubicTo(a, b, c) => [a, b, c].concat(),
                P::Close => Vec::new(),
            }
        }
        assert_eq!(got.len(), want.len(), "{got:?} is not {want:?}");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(std::mem::discriminant(g), std::mem::discriminant(w));
            for (a, b) in numbers(g).iter().zip(numbers(w)) {
                assert!((a - b).abs() < 1e-3, "{g:?} is not {w:?}");
            }
        }
    }

    // A quarter of a circle of radius 10 has its control points 5.5228 along
    // the tangents.

    #[test]
    fn the_two_arc_flags_choose_one_of_four_arcs() {
        // From (10, 0) to (0, 10): the centre is (0, 0) or (10, 10).
        let arc = |flags: &str| parse(&format!("M10 0A10 10 0 {flags} 0 10"))[1..].to_vec();
        close(
            &arc("0 1"),
            &[P::CubicTo([10.0, 5.5228], [5.5228, 10.0], [0.0, 10.0])],
        );
        close(
            &arc("0 0"),
            &[P::CubicTo([4.4772, 0.0], [0.0, 4.4772], [0.0, 10.0])],
        );
        close(
            &arc("1 1"),
            &[
                P::CubicTo([15.5228, 0.0], [20.0, 4.4772], [20.0, 10.0]),
                P::CubicTo([20.0, 15.5228], [15.5228, 20.0], [10.0, 20.0]),
                P::CubicTo([4.4772, 20.0], [0.0, 15.5228], [0.0, 10.0]),
            ],
        );
        close(
            &arc("1 0"),
            &[
                P::CubicTo([10.0, -5.5228], [5.5228, -10.0], [0.0, -10.0]),
                P::CubicTo([-5.5228, -10.0], [-10.0, -5.5228], [-10.0, 0.0]),
                P::CubicTo([-10.0, 5.5228], [-5.5228, 10.0], [0.0, 10.0]),
            ],
        );
    }

    #[test]
    fn an_arc_longer_than_a_quarter_is_split_in_equal_parts() {
        // 120 degrees: two parts of 60.
        close(
            &parse("M10 0A10 10 0 0 1 -5 8.660254"),
            &[
                P::MoveTo([10.0, 0.0]),
                P::CubicTo([10.0, 3.5727], [8.0940, 6.8739], [5.0, 8.6603]),
                P::CubicTo([1.9060, 10.4466], [-1.9060, 10.4466], [-5.0, 8.6603]),
            ],
        );
    }

    #[test]
    fn an_elliptical_arc_stretches_each_axis_by_its_radius() {
        close(
            &parse("M20 0A20 10 0 0 1 0 10"),
            &[
                P::MoveTo([20.0, 0.0]),
                P::CubicTo([20.0, 5.5228], [11.0457, 10.0], [0.0, 10.0]),
            ],
        );
        // The sign of a radius does not matter.
        assert_eq!(
            parse("M20 0A-20 -10 0 0 1 0 10"),
            parse("M20 0A20 10 0 0 1 0 10")
        );
    }

    #[test]
    fn a_turned_ellipse_turns_its_whole_arc() {
        // The same quarter turned by 90 degrees: the long axis is vertical.
        close(
            &parse("M10 0A20 10 90 0 0 0 -20"),
            &[
                P::MoveTo([10.0, 0.0]),
                P::CubicTo([10.0, -11.0457], [5.5228, -20.0], [0.0, -20.0]),
            ],
        );
        // Turned by 30 degrees around (3, 7).
        close(
            &parse("M20.320508 17A20 10 30 0 1 -2 15.660254"),
            &[
                P::MoveTo([20.3205, 17.0]),
                P::CubicTo([17.5591, 21.7829], [7.5659, 21.1831], [-2.0, 15.6603]),
            ],
        );
    }

    #[test]
    fn radii_too_small_to_reach_grow_together() {
        // Half an ellipse 10 wide: the radii 1 and 2 become 5 and 10.
        close(
            &parse("M0 0A1 2 0 0 1 10 0"),
            &[
                P::MoveTo([0.0, 0.0]),
                P::CubicTo([0.0, -5.5228], [2.2386, -10.0], [5.0, -10.0]),
                P::CubicTo([7.7614, -10.0], [10.0, -5.5228], [10.0, 0.0]),
            ],
        );
        // The same on the vertical.
        close(
            &parse("M0 0A2 1 0 0 0 0 10"),
            &[
                P::MoveTo([0.0, 0.0]),
                P::CubicTo([-5.5228, 0.0], [-10.0, 2.2386], [-10.0, 5.0]),
                P::CubicTo([-10.0, 7.7614], [-5.5228, 10.0], [0.0, 10.0]),
            ],
        );
    }

    #[test]
    fn an_arc_without_a_shape_is_a_line_or_nothing() {
        // No height: a line.
        assert_eq!(parse("M1 2A5 0 0 0 1 3 4")[1..], [P::LineTo([3.0, 4.0])]);
        // Back on one axis only is still an arc.
        assert_eq!(parse("M1 2A5 5 0 0 1 1 4").len(), 2);
        assert_eq!(parse("M1 2A5 5 0 0 1 3 2").len(), 2);
        // A radius too large for a number draws nothing, but moves on.
        for path in ["M1 2A1e39 5 0 0 1 3 4l1 1", "M1 2A5 1e39 0 0 1 3 4l1 1"] {
            assert_eq!(
                parse(path),
                [P::MoveTo([1.0, 2.0]), P::LineTo([4.0, 5.0])],
                "{path}"
            );
        }
    }

    #[test]
    fn relative_commands_start_from_the_current_point() {
        assert_eq!(
            parse("M10 20h3v4H1V2"),
            [
                P::MoveTo([10.0, 20.0]),
                P::LineTo([13.0, 20.0]),
                P::LineTo([13.0, 24.0]),
                P::LineTo([1.0, 24.0]),
                P::LineTo([1.0, 2.0]),
            ]
        );
        assert_eq!(
            parse("M10 20c1 2 3 4 5 6q1 3 7 9"),
            [
                P::MoveTo([10.0, 20.0]),
                P::CubicTo([11.0, 22.0], [13.0, 24.0], [15.0, 26.0]),
                P::QuadTo([16.0, 29.0], [22.0, 35.0]),
            ]
        );
        assert_eq!(
            parse("M10 0a10 10 0 0 1 -10 10"),
            parse("M10 0A10 10 0 0 1 0 10")
        );
    }

    #[test]
    fn a_smooth_curve_after_another_command_starts_at_the_current_point() {
        assert_eq!(
            parse("M3 5S1 2 8 9T20 30"),
            [
                P::MoveTo([3.0, 5.0]),
                P::CubicTo([3.0, 5.0], [1.0, 2.0], [8.0, 9.0]),
                P::QuadTo([8.0, 9.0], [20.0, 30.0]),
            ]
        );
        // A line forgets the control point.
        assert_eq!(
            parse("M0 0Q1 3 2 0L5 5T7 7")[3],
            P::QuadTo([5.0, 5.0], [7.0, 7.0])
        );
    }

    #[test]
    fn closing_goes_back_to_the_start_of_the_shape() {
        assert_eq!(
            parse("M2 3l4 5zl1 1"),
            [
                P::MoveTo([2.0, 3.0]),
                P::LineTo([6.0, 8.0]),
                P::Close,
                P::LineTo([3.0, 4.0]),
            ]
        );
        // A number right after it has no command to repeat.
        assert_eq!(parse("M2 3z4 5"), [P::MoveTo([2.0, 3.0]), P::Close]);
    }

    #[test]
    fn a_number_stops_where_it_stops_being_one() {
        assert_eq!(
            parse("M+1 -2.L3,4"),
            [P::MoveTo([1.0, -2.0]), P::LineTo([3.0, 4.0])]
        );
        // An "e" without digits is not an exponent, and not a command.
        assert_eq!(
            parse("M1 2L3 4e+L5 6"),
            [P::MoveTo([1.0, 2.0]), P::LineTo([3.0, 4.0])]
        );
        for broken in ["M1", "M- 1", "M. 1", "M1 1A1 1 0 2 1 3 3"] {
            assert!(parse(broken).len() < 2, "{broken}");
        }
        assert_eq!(parse("M- 1"), []);
    }

    #[test]
    fn parsing_into_a_list_adds_to_what_it_holds() {
        let mut segments = vec![P::Close];
        SvgPathParser::parse_into("M1 2", &mut segments);
        assert_eq!(segments, [P::Close, P::MoveTo([1.0, 2.0])]);
    }
}
