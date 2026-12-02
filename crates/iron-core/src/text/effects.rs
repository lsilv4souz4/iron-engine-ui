//! Text decoration and shadow, as in CSS Text Decoration (`text-decoration`,
//! `text-decoration-thickness`, `text-underline-offset`, `text-shadow`).
//!
//! Both travel in a [`TextDrawCommand`](crate::core::widget::TextDrawCommand)
//! and are drawn by the text renderer with the glyphs of the run, so they follow
//! its width (word spacing included), its clip and its shadows.

/// Which decoration lines a run draws (CSS `text-decoration-line`); combine
/// them with `|`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DecorationLines(u8);

impl DecorationLines {
    /// No line.
    pub const NONE: Self = Self(0);
    /// Line under the text (CSS `underline`).
    pub const UNDERLINE: Self = Self(1);
    /// Line over the text, at the ascent (CSS `overline`).
    pub const OVERLINE: Self = Self(2);
    /// Line through the middle of the text (CSS `line-through`).
    pub const LINE_THROUGH: Self = Self(4);
    /// True when every line of `other` is in `self`.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0 && other.0 != 0
    }
    /// True when no line is set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
    /// Raw bits (for hashing).
    pub fn bits(self) -> u8 {
        self.0
    }
}

impl std::ops::BitOr for DecorationLines {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// Stroke of the decoration lines (CSS `text-decoration-style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DecorationStyle {
    #[default]
    /// One continuous line.
    Solid,
    /// Two parallel lines, each of the thickness, one thickness apart.
    Double,
    /// Round dots, one thickness wide, two thicknesses apart.
    Dotted,
    /// Dashes three thicknesses long with gaps of two.
    Dashed,
    /// A wave.
    Wavy,
}

/// Decoration of a text run (CSS `text-decoration` with
/// `text-decoration-thickness` and `text-underline-offset`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextDecoration {
    /// Lines to draw.
    pub lines: DecorationLines,
    /// Stroke of the lines.
    pub style: DecorationStyle,
    /// Line thickness in dp; `None` takes the font's underline thickness
    /// (CSS `from-font`). Snapped to whole physical pixels, at least one.
    pub thickness: Option<f32>,
    /// Distance in dp from the baseline down to the top of the underline;
    /// `None` takes the font's underline position (CSS `auto`). Only the
    /// underline moves.
    pub underline_offset: Option<f32>,
    /// Linear RGBA color; `None` uses the text color (CSS `currentcolor`).
    pub color: Option<[f32; 4]>,
}

impl TextDecoration {
    /// A solid decoration with `lines`, thickness and position from the font.
    pub fn new(lines: DecorationLines) -> Self {
        Self {
            lines,
            ..Self::default()
        }
    }
    /// Same decoration with the stroke `style`.
    pub fn with_style(mut self, style: DecorationStyle) -> Self {
        self.style = style;
        self
    }
    /// Same decoration with an explicit thickness in dp.
    pub fn with_thickness(mut self, thickness: f32) -> Self {
        self.thickness = thickness
            .is_finite()
            .then_some(thickness.max(0.0))
            .filter(|t| *t > 0.0);
        self
    }
    /// Same decoration with the underline `offset` dp below the baseline.
    pub fn with_underline_offset(mut self, offset: f32) -> Self {
        self.underline_offset = offset.is_finite().then_some(offset);
        self
    }
    /// Same decoration in its own linear RGBA color.
    pub fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = Some(color);
        self
    }
    /// True when it draws nothing.
    pub fn is_none(&self) -> bool {
        self.lines.is_empty()
    }
}

/// One text shadow (CSS `text-shadow`): a copy of the glyphs and decorations
/// drawn under the text, offset and blurred, in one color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextShadow {
    /// Horizontal offset in dp (positive: to the right).
    pub dx: f32,
    /// Vertical offset in dp (positive: down).
    pub dy: f32,
    /// Blur radius in dp (CSS: a Gaussian of standard deviation `blur / 2`);
    /// `0` is a sharp copy.
    pub blur: f32,
    /// Linear RGBA color (straight alpha).
    pub color: [f32; 4],
}

impl TextShadow {
    /// Shadow offset by (`dx`, `dy`) dp, blurred by `blur` dp, in `color`.
    pub fn new(dx: f32, dy: f32, blur: f32, color: [f32; 4]) -> Self {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        Self {
            dx: finite(dx),
            dy: finite(dy),
            blur: finite(blur).clamp(0.0, MAX_SHADOW_BLUR),
            color,
        }
    }
    /// How far, in dp, the shadow reaches past the glyphs on any side.
    pub fn reach(&self) -> f32 {
        self.dx.abs().max(self.dy.abs()) + self.blur * 1.5
    }
}

/// Largest blur radius a shadow keeps, in dp.
pub const MAX_SHADOW_BLUR: f32 = 64.0;
