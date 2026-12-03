//! Attribute value parsers: numbers, lengths, colors, paints, transforms,
//! `viewBox`, `preserveAspectRatio` and the presentation properties.

use crate::scene::vector::MAX_DASH;
use crate::scene::{Affine2, CanvasColor, LineCap, LineJoin};

/// Unit of a [`Length`] after conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Unit {
    /// User units (numbers, `px` and absolute units already converted).
    User,
    /// Percentage of the reference length (0..=100 scale).
    Percent,
}

/// A length or percentage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Length {
    pub(super) v: f32,
    pub(super) unit: Unit,
}

impl Length {
    pub(super) const ZERO: Self = Self::user(0.0);

    pub(super) const fn user(v: f32) -> Self {
        Self {
            v,
            unit: Unit::User,
        }
    }

    pub(super) const fn percent(v: f32) -> Self {
        Self {
            v,
            unit: Unit::Percent,
        }
    }

    /// Resolves against `reference` (the 100% length).
    pub(super) fn resolve(self, reference: f32) -> f32 {
        match self.unit {
            Unit::User => self.v,
            Unit::Percent => self.v * reference / 100.0,
        }
    }

    /// Resolves in `objectBoundingBox` units: numbers and percentages are
    /// fractions of the box.
    pub(super) fn fraction(self) -> f32 {
        match self.unit {
            Unit::User => self.v,
            Unit::Percent => self.v / 100.0,
        }
    }
}

/// Skips whitespace.
pub(super) fn skip_ws(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_ascii_whitespace())
}

/// Skips whitespace and at most one comma.
pub(super) fn skip_sep(s: &str) -> &str {
    let s = skip_ws(s);
    skip_ws(s.strip_prefix(',').unwrap_or(s))
}

/// Parses an SVG number at the start of `s` (no leading whitespace).
pub(super) fn parse_number(s: &str) -> Option<(f32, &str)> {
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let mut i = 0;
    if matches!(b.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut digits = 0;
    while digit(i) {
        i += 1;
        digits += 1;
    }
    if b.get(i) == Some(&b'.') && (digit(i + 1) || digits > 0) {
        i += 1;
        while digit(i) {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if digit(j) {
            while digit(j) {
                j += 1;
            }
            i = j;
        }
    }
    let v: f32 = s.get(..i)?.parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some((v, s.get(i..)?))
}

/// The whole of `s` (trimmed) is one number.
pub(super) fn number(s: &str) -> Option<f32> {
    let (v, rest) = parse_number(skip_ws(s))?;
    skip_ws(rest).is_empty().then_some(v)
}

fn unit_length(v: f32, unit: &str) -> Option<Length> {
    let scale = match unit.to_ascii_lowercase().as_str() {
        "" | "px" => 1.0,
        "%" => return Some(Length::percent(v)),
        "pt" => 4.0 / 3.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        // No font context: 1em = 16 px, 1ex = 8 px.
        "em" | "rem" => 16.0,
        "ex" => 8.0,
        _ => return None,
    };
    let v = v * scale;
    v.is_finite().then_some(Length::user(v))
}

/// Parses one length (`12`, `12px`, `50%`, `1in`...).
pub(super) fn length(s: &str) -> Option<Length> {
    let (v, unit) = parse_number(s.trim())?;
    unit_length(v, unit)
}

/// Parses a comma/whitespace separated list of lengths.
pub(super) fn length_list(s: &str, out: &mut Vec<Length>) -> bool {
    let mut rest = skip_ws(s);
    while !rest.is_empty() {
        let Some((v, after)) = parse_number(rest) else {
            return false;
        };
        let unit_len = after
            .bytes()
            .position(|b| !(b.is_ascii_alphabetic() || b == b'%'))
            .unwrap_or(after.len());
        let Some(l) = after.get(..unit_len).and_then(|u| unit_length(v, u)) else {
            return false;
        };
        out.push(l);
        rest = skip_sep(after.get(unit_len..).unwrap_or(""));
    }
    true
}

/// Parses a comma/whitespace separated list of numbers (stops at the
/// first error, keeping what was read, like `points`).
pub(super) fn number_list(s: &str, out: &mut Vec<f32>) -> bool {
    let mut rest = skip_ws(s);
    while !rest.is_empty() {
        let Some((v, after)) = parse_number(rest) else {
            return false;
        };
        out.push(v);
        rest = skip_sep(after);
    }
    true
}

/// `viewBox` of an `svg` or `symbol`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgViewBox {
    /// Left edge in user units.
    pub x: f32,
    /// Top edge in user units.
    pub y: f32,
    /// Width in user units (positive).
    pub width: f32,
    /// Height in user units (positive).
    pub height: f32,
}

/// Parses `viewBox`; negative sizes are an error (ignored), zero sizes are
/// kept (they disable rendering).
pub(super) fn view_box(s: &str) -> Option<SvgViewBox> {
    let mut v = Vec::with_capacity(4);
    if !number_list(s, &mut v) {
        return None;
    }
    match v.as_slice() {
        &[x, y, width, height] if width >= 0.0 && height >= 0.0 => Some(SvgViewBox {
            x,
            y,
            width,
            height,
        }),
        _ => None,
    }
}

/// `preserveAspectRatio`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct AspectRatio {
    /// `None` = `none` (non-uniform scale); otherwise the x/y alignment as
    /// fractions (0 = min, 0.5 = mid, 1 = max).
    pub(super) align: Option<(f32, f32)>,
    /// `slice` (cover) instead of `meet` (contain).
    pub(super) slice: bool,
}

impl Default for AspectRatio {
    fn default() -> Self {
        Self {
            align: Some((0.5, 0.5)),
            slice: false,
        }
    }
}

pub(super) fn aspect_ratio(s: &str) -> Option<AspectRatio> {
    let mut parts = s.split_ascii_whitespace();
    let mut first = parts.next()?;
    if first == "defer" {
        first = parts.next()?;
    }
    let align = if first == "none" {
        None
    } else {
        let frac = |p: &str| match p {
            "Min" => Some(0.0),
            "Mid" => Some(0.5),
            "Max" => Some(1.0),
            _ => None,
        };
        let x = frac(first.get(1..4)?)?;
        let y = frac(first.get(5..8)?)?;
        if !first.starts_with('x') || first.get(4..5)? != "Y" || first.len() != 8 {
            return None;
        }
        Some((x, y))
    };
    let slice = match parts.next() {
        None | Some("meet") => false,
        Some("slice") => true,
        Some(_) => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(AspectRatio { align, slice })
}

/// Maps `vb` into the viewport rectangle `(x, y, w, h)`.
pub(super) fn view_box_transform(
    vb: SvgViewBox,
    par: AspectRatio,
    viewport: (f32, f32, f32, f32),
) -> Affine2 {
    let (vx, vy, vw, vh) = viewport;
    let sx = vw / vb.width;
    let sy = vh / vb.height;
    let Some((ax, ay)) = par.align else {
        return Affine2([sx, 0.0, 0.0, sy, vx - vb.x * sx, vy - vb.y * sy]);
    };
    let s = if par.slice { sx.max(sy) } else { sx.min(sy) };
    let tx = vx - vb.x * s + ax * (vw - vb.width * s);
    let ty = vy - vb.y * s + ay * (vh - vb.height * s);
    Affine2([s, 0.0, 0.0, s, tx, ty])
}

/// Parses a `transform` list. A syntax error invalidates the whole list.
pub(super) fn transform(s: &str) -> Option<Affine2> {
    let mut total = Affine2::IDENTITY;
    let mut rest = skip_ws(s);
    let mut args = Vec::with_capacity(6);
    while !rest.is_empty() {
        let name_len = rest.bytes().position(|b| !b.is_ascii_alphabetic())?;
        let name = rest.get(..name_len)?;
        rest = skip_ws(rest.get(name_len..)?);
        rest = rest.strip_prefix('(')?;
        let close = rest.find(')')?;
        args.clear();
        if !number_list(rest.get(..close)?, &mut args) {
            return None;
        }
        rest = skip_sep(rest.get(close + 1..)?);
        let deg = |a: f32| a.to_radians();
        let m = match (name, args.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => Affine2([a, b, c, d, e, f]),
            ("translate", &[x]) => Affine2::translation(x, 0.0),
            ("translate", &[x, y]) => Affine2::translation(x, y),
            ("scale", &[x]) => Affine2::scale(x, x),
            ("scale", &[x, y]) => Affine2::scale(x, y),
            ("rotate", &[a]) => Affine2::rotation(deg(a)),
            ("rotate", &[a, cx, cy]) => Affine2::rotation(deg(a)).around(cx, cy),
            ("skewX", &[a]) => Affine2([1.0, 0.0, deg(a).tan(), 1.0, 0.0, 0.0]),
            ("skewY", &[a]) => Affine2([1.0, deg(a).tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => return None,
        };
        // `A B` maps p to A·B·p: B applies first.
        total = m.then(total);
    }
    total.0.iter().all(|v| v.is_finite()).then_some(total)
}

/// A color value: a concrete color or `currentColor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ColorValue {
    Rgba(CanvasColor),
    CurrentColor,
}

/// A `fill`/`stroke` value as declared.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PaintValue {
    None,
    Color(ColorValue),
    /// `url(#id) [fallback]`; `id` is `None` for an external reference.
    Url {
        id: Option<String>,
        fallback: Option<ColorValue>,
    },
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn to_u8(v: f32) -> u8 {
    if v.is_finite() {
        v.round().clamp(0.0, 255.0) as u8
    } else {
        0
    }
}

/// Parses the arguments of `rgb()`/`hsl()` (comma or space syntax, with an
/// optional `/ alpha`). Each item is `(value, is_percent)`.
fn color_args(s: &str) -> Option<Vec<(f32, bool)>> {
    let mut out = Vec::with_capacity(4);
    let mut rest = skip_ws(s);
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('/') {
            rest = skip_ws(r);
            continue;
        }
        let (v, after) = parse_number(rest)?;
        let unit_len = after
            .bytes()
            .position(|b| !(b.is_ascii_alphabetic() || b == b'%'))
            .unwrap_or(after.len());
        let unit = after.get(..unit_len)?;
        let pct = match unit {
            "%" => true,
            "" | "deg" => false,
            _ => return None,
        };
        out.push((v, pct));
        rest = skip_sep(after.get(unit_len..)?);
        if out.len() > 4 {
            return None;
        }
    }
    Some(out)
}

fn alpha_of(arg: Option<&(f32, bool)>) -> u8 {
    match arg {
        None => 255,
        Some(&(v, true)) => to_u8(v * 2.55),
        Some(&(v, false)) => to_u8(v * 255.0),
    }
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (
        channel(h + 1.0 / 3.0) * 255.0,
        channel(h) * 255.0,
        channel(h - 1.0 / 3.0) * 255.0,
    )
}

/// Parses a CSS color (named, `#rgb[a]`, `#rrggbb[aa]`, `rgb[a]()`,
/// `hsl[a]()`, `transparent`, `currentColor`).
pub(super) fn color(s: &str) -> Option<ColorValue> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("currentcolor") {
        return Some(ColorValue::CurrentColor);
    }
    if let Some(hex) = s.strip_prefix('#') {
        let d: Option<Vec<u8>> = hex.bytes().map(hex_digit).collect();
        let d = d?;
        let c = match *d.as_slice() {
            [r, g, b] => CanvasColor::rgba(r * 17, g * 17, b * 17, 255),
            [r, g, b, a] => CanvasColor::rgba(r * 17, g * 17, b * 17, a * 17),
            [r1, r2, g1, g2, b1, b2] => {
                CanvasColor::rgba(r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, 255)
            }
            [r1, r2, g1, g2, b1, b2, a1, a2] => {
                CanvasColor::rgba(r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, a1 * 16 + a2)
            }
            _ => return None,
        };
        return Some(ColorValue::Rgba(c));
    }
    if let Some(open) = s.find('(') {
        let name = s.get(..open)?.trim().to_ascii_lowercase();
        let inner = s.get(open + 1..)?.strip_suffix(')')?;
        let args = color_args(inner)?;
        if !(3..=4).contains(&args.len()) {
            return None;
        }
        let a = alpha_of(args.get(3));
        let get = |i: usize| args.get(i).copied().unwrap_or((0.0, false));
        let c = match name.as_str() {
            "rgb" | "rgba" => {
                let ch = |(v, pct): (f32, bool)| to_u8(if pct { v * 2.55 } else { v });
                CanvasColor::rgba(ch(get(0)), ch(get(1)), ch(get(2)), a)
            }
            "hsl" | "hsla" => {
                let frac = |(v, _): (f32, bool)| v / 100.0;
                let (r, g, b) = hsl_to_rgb(get(0).0, frac(get(1)), frac(get(2)));
                CanvasColor::rgba(to_u8(r), to_u8(g), to_u8(b), a)
            }
            _ => return None,
        };
        return Some(ColorValue::Rgba(c));
    }
    if s.eq_ignore_ascii_case("transparent") {
        return Some(ColorValue::Rgba(CanvasColor::TRANSPARENT));
    }
    NAMED_COLORS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(s))
        .map(|&(_, rgb)| ColorValue::Rgba(CanvasColor::from_argb(0xff00_0000 | rgb)))
}

/// Parses `url(#id)` with an optional fallback; returns `None` when `s` is
/// not a `url()`.
fn url(s: &str) -> Option<(Option<String>, &str)> {
    let inner = s.strip_prefix("url(")?;
    let close = inner.find(')')?;
    let target = inner.get(..close)?.trim();
    let target = target
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .or_else(|| target.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))
        .unwrap_or(target)
        .trim();
    let id = target
        .strip_prefix('#')
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    Some((id, inner.get(close + 1..)?.trim()))
}

/// Parses a `fill`/`stroke` paint.
pub(super) fn paint(s: &str) -> Option<PaintValue> {
    let s = s.trim();
    if s == "none" {
        return Some(PaintValue::None);
    }
    if let Some((id, rest)) = url(s) {
        let fallback = match rest {
            "" | "none" => None,
            other => Some(color(other)?),
        };
        return Some(PaintValue::Url { id, fallback });
    }
    color(s).map(PaintValue::Color)
}

/// Parses a `clip-path` reference: `Some(None)` for `none`.
pub(super) fn clip_ref(s: &str) -> Option<Option<String>> {
    let s = s.trim();
    if s == "none" {
        return Some(None);
    }
    let (id, rest) = url(s)?;
    rest.is_empty().then_some(id)
}

/// Parses an opacity (`0.5` or `50%`), clamped to `0..=1`.
pub(super) fn opacity(s: &str) -> Option<f32> {
    let l = length(s)?;
    Some(l.fraction().clamp(0.0, 1.0))
}

/// Parses an `href` that points into the same document.
pub(super) fn local_href(s: &str) -> Option<String> {
    s.trim()
        .strip_prefix('#')
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// Normalized dash pattern (at most [`MAX_DASH`] entries, even count).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Dash {
    pub(super) values: [Length; MAX_DASH],
    pub(super) len: usize,
}

/// `stroke-dasharray`: `Some(None)` for `none`; an invalid list (negative
/// values) disables dashing, as in SVG.
pub(super) fn dash(s: &str) -> Option<Option<Dash>> {
    let s = s.trim();
    if s == "none" {
        return Some(None);
    }
    let mut list = Vec::new();
    if !length_list(s, &mut list) || list.iter().any(|l| l.v < 0.0) || list.is_empty() {
        return Some(None);
    }
    if list.iter().all(|l| l.v == 0.0) {
        return Some(None);
    }
    if list.len() % 2 == 1 {
        let copy = list.clone();
        list.extend(copy);
    }
    let mut values = [Length::ZERO; MAX_DASH];
    let mut len = 0;
    for (dst, v) in values.iter_mut().zip(list.iter()) {
        *dst = *v;
        len += 1;
    }
    len -= len % 2;
    Some(Some(Dash { values, len }))
}

/// Declared (not yet inherited) presentation properties of an element.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Declared {
    pub(super) fill: Option<PaintValue>,
    pub(super) fill_opacity: Option<f32>,
    pub(super) fill_even_odd: Option<bool>,
    pub(super) stroke: Option<PaintValue>,
    pub(super) stroke_opacity: Option<f32>,
    pub(super) stroke_width: Option<Length>,
    pub(super) line_cap: Option<LineCap>,
    pub(super) line_join: Option<LineJoin>,
    pub(super) miter_limit: Option<f32>,
    pub(super) dash: Option<Option<Dash>>,
    pub(super) dash_offset: Option<Length>,
    pub(super) clip_even_odd: Option<bool>,
    pub(super) visible: Option<bool>,
    pub(super) color: Option<CanvasColor>,
    pub(super) opacity: Option<f32>,
    pub(super) display_none: bool,
    pub(super) clip_path: Option<Option<String>>,
    pub(super) stop_color: Option<ColorValue>,
    pub(super) stop_opacity: Option<f32>,
}

impl Declared {
    /// Applies one property (presentation attribute or `style` entry).
    /// Unknown properties and invalid values are ignored, as in CSS.
    pub(super) fn apply(&mut self, name: &str, value: &str) {
        let value = value.trim();
        let value = value
            .strip_suffix("!important")
            .map_or(value, str::trim_end);
        if value == "inherit" {
            return;
        }
        match name {
            "fill" => self.fill = paint(value).or(self.fill.take()),
            "fill-opacity" => self.fill_opacity = opacity(value).or(self.fill_opacity),
            "fill-rule" => self.fill_even_odd = rule(value).or(self.fill_even_odd),
            "stroke" => self.stroke = paint(value).or(self.stroke.take()),
            "stroke-opacity" => self.stroke_opacity = opacity(value).or(self.stroke_opacity),
            "stroke-width" => {
                self.stroke_width = length(value).filter(|l| l.v >= 0.0).or(self.stroke_width)
            }
            "stroke-linecap" => {
                let cap = match value {
                    "butt" => Some(LineCap::Butt),
                    "round" => Some(LineCap::Round),
                    "square" => Some(LineCap::Square),
                    _ => None,
                };
                self.line_cap = cap.or(self.line_cap);
            }
            "stroke-linejoin" => {
                let join = match value {
                    "miter" | "miter-clip" | "arcs" => Some(LineJoin::Miter),
                    "round" => Some(LineJoin::Round),
                    "bevel" => Some(LineJoin::Bevel),
                    _ => None,
                };
                self.line_join = join.or(self.line_join);
            }
            "stroke-miterlimit" => {
                self.miter_limit = number(value).filter(|v| *v >= 1.0).or(self.miter_limit)
            }
            "stroke-dasharray" => self.dash = dash(value).or(self.dash),
            "stroke-dashoffset" => self.dash_offset = length(value).or(self.dash_offset),
            "clip-rule" => self.clip_even_odd = rule(value).or(self.clip_even_odd),
            "visibility" => {
                let v = match value {
                    "visible" => Some(true),
                    "hidden" | "collapse" => Some(false),
                    _ => None,
                };
                self.visible = v.or(self.visible);
            }
            "color" => {
                if let Some(ColorValue::Rgba(c)) = color(value) {
                    self.color = Some(c);
                }
            }
            "opacity" => self.opacity = opacity(value).or(self.opacity),
            "display" => self.display_none = value == "none",
            "clip-path" => self.clip_path = clip_ref(value).or(self.clip_path.take()),
            "stop-color" => self.stop_color = color(value).or(self.stop_color),
            "stop-opacity" => self.stop_opacity = opacity(value).or(self.stop_opacity),
            _ => {}
        }
    }

    /// Applies the declarations of a `style` attribute.
    pub(super) fn apply_style(&mut self, style: &str) {
        for decl in style.split(';') {
            if let Some((name, value)) = decl.split_once(':') {
                self.apply(name.trim(), value);
            }
        }
    }
}

fn rule(s: &str) -> Option<bool> {
    match s {
        "nonzero" => Some(false),
        "evenodd" => Some(true),
        _ => None,
    }
}

/// CSS named colors (`0xRRGGBB`).
const NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];
