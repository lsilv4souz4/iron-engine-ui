//! Text contrast (WCAG 2.x) over the drawn scene.
//!
//! Colors arrive linear (as the GPU receives them), so relative luminance
//! is the direct weighted sum, without the sRGB curve.

use super::snapshot::Rect;

/// Relative luminance of a linear RGB color.
pub fn relative_luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// `top` with alpha over an opaque `bottom` (linear space).
pub fn blend(top: [f32; 4], bottom: [f32; 3]) -> [f32; 3] {
    let a = top[3].clamp(0.0, 1.0);
    [
        top[0] * a + bottom[0] * (1.0 - a),
        top[1] * a + bottom[1] * (1.0 - a),
        top[2] * a + bottom[2] * (1.0 - a),
    ]
}

/// Contrast ratio between text and background, from 1 to 21.
pub fn contrast_ratio(fg: [f32; 4], bg: [f32; 3]) -> f32 {
    let fg = blend(fg, bg);
    let (a, b) = (relative_luminance(fg), relative_luminance(bg));
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

/// AA minimum: 3:1 for large text (>= 18 pt, or >= 14 pt bold), 4.5:1 otherwise.
pub fn minimum_ratio(size_pt: u32, weight: u16) -> f32 {
    if size_pt >= 18 || (size_pt >= 14 && weight >= 700) {
        3.0
    } else {
        4.5
    }
}

/// A piece of drawn text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSample {
    /// The text.
    pub text: String,
    /// Approximate rectangle of the piece.
    pub rect: Rect,
    /// Size in points.
    pub size_pt: u32,
    /// Weight (0 = regular).
    pub weight: u16,
    /// Linear RGBA color.
    pub color: [f32; 4],
}

/// A painted rectangle, in paint order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintedRect {
    /// Rectangle.
    pub rect: Rect,
    /// Clip in which it was painted.
    pub clip: Rect,
    /// Linear RGBA background color.
    pub color: [f32; 4],
}

/// Text with contrast below the minimum.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastIssue {
    /// The piece of text.
    pub sample: TextSample,
    /// Composite background color, linear RGB.
    pub background: [f32; 3],
    /// Measured ratio.
    pub ratio: f32,
    /// Required ratio.
    pub required: f32,
}

/// Approximate rectangle of a text with its baseline at `baseline`.
pub fn estimate_text_rect(text: &str, x: f32, baseline: f32, size_pt: u32) -> Rect {
    let size = size_pt as f32;
    Rect {
        x,
        y: baseline - size,
        width: text.chars().count() as f32 * size * 0.55,
        height: size * 1.25,
    }
}

/// The point of a text whose background [`check_contrast`] reads:
/// half a glyph in from its start, at mid height.
pub fn text_sample_point(rect: &Rect) -> (f32, f32) {
    (
        rect.x + rect.width.min(rect.height) * 0.5,
        rect.y + rect.height * 0.5,
    )
}

/// Background composited under the point: `base` and, on top, each rectangle that covers it.
pub fn background_at(x: f32, y: f32, base: [f32; 3], painted: &[PaintedRect]) -> [f32; 3] {
    let mut color = base;
    for p in painted {
        if p.color[3] > 0.0 && p.rect.contains(x, y) && p.clip.contains(x, y) {
            color = blend(p.color, color);
        }
    }
    color
}

/// Measures each text against the background under its center; returns those that fail.
/// Empty or transparent texts are ignored.
pub fn check_contrast(
    texts: &[TextSample],
    painted: &[PaintedRect],
    base: [f32; 3],
) -> Vec<ContrastIssue> {
    let mut issues = Vec::new();
    for t in texts {
        if t.text.trim().is_empty() || t.color[3] <= 0.01 {
            continue;
        }
        let (cx, cy) = text_sample_point(&t.rect);
        let background = background_at(cx, cy, base, painted);
        let ratio = contrast_ratio(t.color, background);
        let required = minimum_ratio(t.size_pt, t.weight);
        if ratio + 1e-3 < required {
            issues.push(ContrastIssue {
                sample: t.clone(),
                background,
                ratio,
                required,
            });
        }
    }
    issues
}
