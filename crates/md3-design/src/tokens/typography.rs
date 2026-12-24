//! MD3 Typography Tokens (15 styles of the official scale)

#[derive(Debug, Clone, Copy, PartialEq)]
/// Text style: size, line height, weight and letter spacing.
pub struct TextStyle {
    /// Font size.
    pub font_size: f32,
    /// Line height.
    pub line_height: f32,
    /// Font weight, from 100 to 900.
    pub font_weight: u16,
    /// Letter spacing.
    pub letter_spacing: f32,
}

impl TextStyle {
    /// Creates a text style with the given values.
    pub const fn new(
        font_size: f32,
        line_height: f32,
        font_weight: u16,
        letter_spacing: f32,
    ) -> Self {
        Self {
            font_size,
            line_height,
            font_weight,
            letter_spacing,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// MD3 typography scale, with the 15 official styles.
pub struct TypographyScale {
    /// Display large style.
    pub display_large: TextStyle,
    /// Display medium style.
    pub display_medium: TextStyle,
    /// Display small style.
    pub display_small: TextStyle,
    /// Headline large style.
    pub headline_large: TextStyle,
    /// Headline medium style.
    pub headline_medium: TextStyle,
    /// Headline small style.
    pub headline_small: TextStyle,
    /// Title large style.
    pub title_large: TextStyle,
    /// Title medium style.
    pub title_medium: TextStyle,
    /// Title small style.
    pub title_small: TextStyle,
    /// Body large style.
    pub body_large: TextStyle,
    /// Body medium style.
    pub body_medium: TextStyle,
    /// Body small style.
    pub body_small: TextStyle,
    /// Label large style.
    pub label_large: TextStyle,
    /// Label medium style.
    pub label_medium: TextStyle,
    /// Label small style.
    pub label_small: TextStyle,
}

impl TypographyScale {
    /// Emphasized styles of Material 3 Expressive: regular (400) styles move
    /// to medium (500) and medium (500) styles to bold (700), with the same
    /// sizes and line heights. Use for titles, selected labels and hero text.
    pub fn emphasized(&self) -> Self {
        let e = |s: TextStyle| TextStyle {
            font_weight: if s.font_weight < 500 { 500 } else { 700 },
            ..s
        };
        Self {
            display_large: e(self.display_large),
            display_medium: e(self.display_medium),
            display_small: e(self.display_small),
            headline_large: e(self.headline_large),
            headline_medium: e(self.headline_medium),
            headline_small: e(self.headline_small),
            title_large: e(self.title_large),
            title_medium: e(self.title_medium),
            title_small: e(self.title_small),
            body_large: e(self.body_large),
            body_medium: e(self.body_medium),
            body_small: e(self.body_small),
            label_large: e(self.label_large),
            label_medium: e(self.label_medium),
            label_small: e(self.label_small),
        }
    }
}

impl Default for TypographyScale {
    fn default() -> Self {
        Self {
            // Display
            display_large: TextStyle::new(57.0, 64.0, 400, -0.25),
            display_medium: TextStyle::new(45.0, 52.0, 400, 0.0),
            display_small: TextStyle::new(36.0, 44.0, 400, 0.0),
            // Headline
            headline_large: TextStyle::new(32.0, 40.0, 400, 0.0),
            headline_medium: TextStyle::new(28.0, 36.0, 400, 0.0),
            headline_small: TextStyle::new(24.0, 32.0, 400, 0.0),
            // Title
            title_large: TextStyle::new(22.0, 28.0, 400, 0.0),
            title_medium: TextStyle::new(16.0, 24.0, 500, 0.15),
            title_small: TextStyle::new(14.0, 20.0, 500, 0.1),
            // Body
            body_large: TextStyle::new(16.0, 24.0, 400, 0.5),
            body_medium: TextStyle::new(14.0, 20.0, 400, 0.25),
            body_small: TextStyle::new(12.0, 16.0, 400, 0.4),
            // Label
            label_large: TextStyle::new(14.0, 20.0, 500, 0.1),
            label_medium: TextStyle::new(12.0, 16.0, 500, 0.5),
            label_small: TextStyle::new(11.0, 16.0, 500, 0.5),
        }
    }
}
