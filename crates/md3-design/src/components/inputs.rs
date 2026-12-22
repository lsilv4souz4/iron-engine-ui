//! Sizes of the selection, text entry and picker components.
//!
//! Each group carries the built-in values and the ones of the other visual
//! profiles as constants.

/// Segmented button: the inside of a segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentedMetrics {
    /// Side padding of a segment.
    pub padding: f32,
    /// Space between the icon and the label.
    pub icon_gap: f32,
}

impl SegmentedMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        padding: 12.0,
        icon_gap: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        padding: 14.0,
        icon_gap: 6.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        padding: 8.0,
        icon_gap: 6.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        padding: 10.0,
        icon_gap: 6.0,
    };
}

/// Rating: the glyphs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RatingMetrics {
    /// Side of a glyph.
    pub glyph: f32,
}

impl RatingMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self { glyph: 24.0 };
    /// `MD3Glass`.
    pub const GLASS: Self = Self { glyph: 26.0 };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self { glyph: 20.0 };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self { glyph: 22.0 };
}

/// Chips field: label and chips.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChipsFieldMetrics {
    /// Height of the label line above the chips.
    pub label_slot: f32,
    /// Space between chips.
    pub chip_gap: f32,
}

impl ChipsFieldMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        label_slot: 20.0,
        chip_gap: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        label_slot: 20.0,
        chip_gap: 8.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        label_slot: 18.0,
        chip_gap: 4.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        label_slot: 18.0,
        chip_gap: 6.0,
    };
}

/// Password field: the strength meter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PasswordMeterMetrics {
    /// Height of the bar.
    pub bar_height: f32,
    /// Space between the field and the bar.
    pub bar_top_gap: f32,
    /// Space between the bar and its text.
    pub text_gap: f32,
    /// Space between the segments of the bar.
    pub segment_gap: f32,
    /// Space before and after the bar.
    pub inset: f32,
}

impl PasswordMeterMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        bar_height: 4.0,
        bar_top_gap: 8.0,
        text_gap: 4.0,
        segment_gap: 4.0,
        inset: 16.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        bar_height: 5.0,
        bar_top_gap: 8.0,
        text_gap: 4.0,
        segment_gap: 3.0,
        inset: 14.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        bar_height: 2.0,
        bar_top_gap: 6.0,
        text_gap: 4.0,
        segment_gap: 2.0,
        inset: 0.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        bar_height: 3.0,
        bar_top_gap: 6.0,
        text_gap: 4.0,
        segment_gap: 2.0,
        inset: 0.0,
    };
}

/// Stepper: the numbered circles and what joins them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepperMetrics {
    /// Diameter of the circle of a step.
    pub circle: f32,
    /// Side of the check mark of a done step.
    pub check: f32,
    /// Thickness of the line between steps.
    pub connector: f32,
    /// Space between a circle and the line or the text.
    pub gap: f32,
}

impl StepperMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        circle: 24.0,
        check: 16.0,
        connector: 2.0,
        gap: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        circle: 28.0,
        check: 18.0,
        connector: 2.0,
        gap: 8.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        circle: 20.0,
        check: 14.0,
        connector: 1.0,
        gap: 6.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        circle: 20.0,
        check: 14.0,
        connector: 1.0,
        gap: 6.0,
    };
}

/// Select: the rows of the list and the field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectMetrics {
    /// Width a leading mark or icon takes.
    pub lead: f32,
    /// Side of an icon.
    pub icon: f32,
    /// Height of a divider row.
    pub divider_row: f32,
}

impl SelectMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        lead: 40.0,
        icon: 24.0,
        divider_row: 9.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        lead: 40.0,
        icon: 22.0,
        divider_row: 9.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        lead: 32.0,
        icon: 20.0,
        divider_row: 5.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        lead: 32.0,
        icon: 20.0,
        divider_row: 9.0,
    };
}

/// Suggestion panel of an autocomplete field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SuggestionMetrics {
    /// Height of a suggestion.
    pub row: f32,
    /// Space above and below the suggestions.
    pub panel_padding: f32,
    /// Side of the loading spinner.
    pub spinner: f32,
}

impl SuggestionMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        row: 48.0,
        panel_padding: 8.0,
        spinner: 24.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        row: 44.0,
        panel_padding: 6.0,
        spinner: 22.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        row: 32.0,
        panel_padding: 4.0,
        spinner: 20.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        row: 40.0,
        panel_padding: 4.0,
        spinner: 20.0,
    };
}

/// Color spectrum picker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectrumMetrics {
    /// Height of the saturation and value square.
    pub square_height: f32,
    /// Height of a hue or alpha row.
    pub bar_height: f32,
    /// Height of the track painted in that row.
    pub track_height: f32,
    /// Radius of a thumb.
    pub thumb_radius: f32,
    /// Side of a color swatch.
    pub swatch: f32,
    /// Space between swatches.
    pub swatch_gap: f32,
    /// Side of the preview of the picked color.
    pub preview: f32,
}

impl SpectrumMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        square_height: 168.0,
        bar_height: 24.0,
        track_height: 14.0,
        thumb_radius: 9.0,
        swatch: 36.0,
        swatch_gap: 12.0,
        preview: 48.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        square_height: 180.0,
        bar_height: 28.0,
        track_height: 16.0,
        thumb_radius: 11.0,
        swatch: 36.0,
        swatch_gap: 12.0,
        preview: 52.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        square_height: 140.0,
        bar_height: 20.0,
        track_height: 10.0,
        thumb_radius: 7.0,
        swatch: 28.0,
        swatch_gap: 8.0,
        preview: 36.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        square_height: 160.0,
        bar_height: 20.0,
        track_height: 8.0,
        thumb_radius: 7.0,
        swatch: 28.0,
        swatch_gap: 8.0,
        preview: 40.0,
    };
}

/// Wheel picker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelMetrics {
    /// Height of a row of the wheel.
    pub row_height: f32,
}

impl WheelMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self { row_height: 40.0 };
    /// `MD3Glass`.
    pub const GLASS: Self = Self { row_height: 36.0 };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self { row_height: 32.0 };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self { row_height: 36.0 };
}
