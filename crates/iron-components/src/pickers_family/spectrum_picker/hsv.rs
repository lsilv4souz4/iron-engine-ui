//! HSV color model and hexadecimal text: conversions to and from RGB, and
//! reading and writing `#RRGGBB` / `#AARRGGBB`.
//! Split out of `spectrum_picker.rs`; every public item keeps its
//! `crate::widgets::spectrum_picker` path.

use super::*;

/// Color in HSV: hue `0..=360`, saturation and brightness `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Hsv {
    pub(super) h: f64,
    pub(super) s: f64,
    pub(super) v: f64,
}

pub(super) fn hsv_to_rgb(hsv: Hsv) -> (u8, u8, u8) {
    let h = hsv.h.rem_euclid(360.0) / 60.0;
    let s = hsv.s.clamp(0.0, 1.0);
    let v = hsv.v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let byte = |f: f64| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (byte(r), byte(g), byte(b))
}

/// RGB to HSV; without chroma (gray) keeps the hue of `previous`, and black
/// also keeps the saturation.
pub(super) fn rgb_to_hsv(r: u8, g: u8, b: u8, previous: Hsv) -> Hsv {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let v = max;
    if max <= 0.0 {
        return Hsv {
            h: previous.h,
            s: previous.s,
            v: 0.0,
        };
    }
    let s = d / max;
    if d <= 0.0 {
        return Hsv {
            h: previous.h,
            s: 0.0,
            v,
        };
    }
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    Hsv { h, s, v }
}

/// Reads `#RGB`, `#RRGGBB` and, with opacity, `#RRGGBBAA` (with or without `#`).
pub(super) fn parse_hex(text: &str, alpha: bool) -> Option<Argb> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    if digits.len() == 8 && alpha && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        let value = u32::from_str_radix(digits, 16).ok()?;
        return Some(Argb((value >> 8) | ((value & 0xFF) << 24)));
    }
    crate::pickers_family::color_field::parse_hex_color(digits)
}

pub(super) fn hex_of(color: Argb, alpha: bool) -> String {
    if alpha {
        format!("{}{:02X}", color.to_hex(), color.a())
    } else {
        color.to_hex()
    }
}
