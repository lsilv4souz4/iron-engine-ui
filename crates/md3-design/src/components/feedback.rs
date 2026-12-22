//! Sizes of the image, progress, loading and diagnostic components.
//!
//! Each group carries the built-in values and the ones of the other visual
//! profiles as constants.

/// Skeleton placeholders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkeletonMetrics {
    /// Height of a text line.
    pub line: f32,
    /// Space between lines.
    pub line_gap: f32,
    /// Height of a list item.
    pub list_item: f32,
    /// Diameter of the avatar of a list item.
    pub list_avatar: f32,
    /// Space before the avatar.
    pub list_leading: f32,
    /// Space between the avatar and the text.
    pub list_text_gap: f32,
}

impl SkeletonMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        line: 16.0,
        line_gap: 8.0,
        list_item: 56.0,
        list_avatar: 40.0,
        list_leading: 16.0,
        list_text_gap: 16.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        line: 16.0,
        line_gap: 8.0,
        list_item: 52.0,
        list_avatar: 36.0,
        list_leading: 16.0,
        list_text_gap: 12.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        line: 12.0,
        line_gap: 6.0,
        list_item: 36.0,
        list_avatar: 28.0,
        list_leading: 12.0,
        list_text_gap: 8.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        line: 14.0,
        line_gap: 8.0,
        list_item: 44.0,
        list_avatar: 32.0,
        list_leading: 12.0,
        list_text_gap: 12.0,
    };
}

/// Loading indicator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadingMetrics {
    /// Side of the container.
    pub container: f32,
    /// Side of the moving shape.
    pub active: f32,
}

impl LoadingMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        container: 48.0,
        active: 38.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        container: 44.0,
        active: 34.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        container: 32.0,
        active: 24.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        container: 40.0,
        active: 30.0,
    };
}

/// Progress indicators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressMetrics {
    /// Thickness of the track.
    pub thickness: f32,
    /// Space between the active and the inactive track.
    pub track_gap: f32,
    /// Diameter of the stop mark at the end of the track.
    pub stop: f32,
    /// Height of the wavy linear indicator.
    pub wavy_height: f32,
    /// Amplitude of the wave of the linear indicator.
    pub wave_amplitude: f32,
    /// Diameter of the circular indicator.
    pub circular: f32,
    /// Diameter of the wavy circular indicator.
    pub circular_wavy: f32,
}

impl ProgressMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        thickness: 4.0,
        track_gap: 4.0,
        stop: 4.0,
        wavy_height: 10.0,
        wave_amplitude: 3.0,
        circular: 40.0,
        circular_wavy: 48.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        thickness: 6.0,
        track_gap: 0.0,
        stop: 0.0,
        wavy_height: 10.0,
        wave_amplitude: 3.0,
        circular: 36.0,
        circular_wavy: 44.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        thickness: 2.0,
        track_gap: 0.0,
        stop: 0.0,
        wavy_height: 8.0,
        wave_amplitude: 2.0,
        circular: 24.0,
        circular_wavy: 32.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        thickness: 3.0,
        track_gap: 0.0,
        stop: 0.0,
        wavy_height: 8.0,
        wave_amplitude: 2.0,
        circular: 32.0,
        circular_wavy: 40.0,
    };
}

/// Meter group.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterMetrics {
    /// Thickness of the track.
    pub track: f32,
    /// Space between segments.
    pub segment_gap: f32,
    /// Length of a vertical meter.
    pub vertical_length: f32,
    /// Height of a legend row.
    pub row: f32,
    /// Space between the track and the legend.
    pub legend_gap: f32,
    /// Width of a legend column.
    pub legend_column: f32,
    /// Diameter of a legend dot.
    pub dot: f32,
    /// Distance from the start of a legend entry to its text.
    pub dot_text_gap: f32,
}

impl MeterMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        track: 8.0,
        segment_gap: 2.0,
        vertical_length: 160.0,
        row: 24.0,
        legend_gap: 12.0,
        legend_column: 200.0,
        dot: 8.0,
        dot_text_gap: 16.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        track: 10.0,
        segment_gap: 2.0,
        vertical_length: 160.0,
        row: 24.0,
        legend_gap: 12.0,
        legend_column: 200.0,
        dot: 10.0,
        dot_text_gap: 18.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        track: 4.0,
        segment_gap: 1.0,
        vertical_length: 140.0,
        row: 20.0,
        legend_gap: 8.0,
        legend_column: 180.0,
        dot: 8.0,
        dot_text_gap: 14.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        track: 6.0,
        segment_gap: 1.0,
        vertical_length: 160.0,
        row: 22.0,
        legend_gap: 12.0,
        legend_column: 200.0,
        dot: 6.0,
        dot_text_gap: 14.0,
    };
}

/// Keyboard key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KbdMetrics {
    /// Thickness of the edge of a key.
    pub edge: f32,
    /// Thickness of the bottom edge of a key.
    pub bottom_edge: f32,
}

impl KbdMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        edge: 1.0,
        bottom_edge: 2.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        edge: 1.0,
        bottom_edge: 2.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        edge: 1.0,
        bottom_edge: 1.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        edge: 1.0,
        bottom_edge: 1.0,
    };
}

/// Full-window image preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImagePreviewMetrics {
    /// Space around the image.
    pub margin: f32,
    /// Side of the close button.
    pub close: f32,
}

impl ImagePreviewMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        margin: 48.0,
        close: 40.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        margin: 48.0,
        close: 44.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        margin: 32.0,
        close: 32.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        margin: 40.0,
        close: 36.0,
    };
}

/// Dictation button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DictationMetrics {
    /// Space between the button and its status.
    pub gap: f32,
    /// Padding of the status bubble.
    pub bubble_padding: f32,
    /// Widest status.
    pub status_max_width: f32,
    /// Thickness of the listening ring.
    pub ring: f32,
}

impl DictationMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        gap: 8.0,
        bubble_padding: 8.0,
        status_max_width: 280.0,
        ring: 2.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        gap: 8.0,
        bubble_padding: 10.0,
        status_max_width: 280.0,
        ring: 3.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        gap: 6.0,
        bubble_padding: 6.0,
        status_max_width: 240.0,
        ring: 2.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        gap: 8.0,
        bubble_padding: 8.0,
        status_max_width: 260.0,
        ring: 1.0,
    };
}

/// Bezier curve editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BezierEditorMetrics {
    /// Side of the editing square.
    pub size: f32,
    /// Radius of a handle.
    pub handle: f32,
    /// Radius of a pressed handle.
    pub handle_pressed: f32,
    /// Height of the preview track.
    pub preview_track: f32,
    /// Width of a preset.
    pub preset_width: f32,
    /// Height of a preset.
    pub preset_height: f32,
    /// Space between presets.
    pub preset_gap: f32,
}

impl BezierEditorMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        size: 200.0,
        handle: 8.0,
        handle_pressed: 11.0,
        preview_track: 32.0,
        preset_width: 64.0,
        preset_height: 56.0,
        preset_gap: 8.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        size: 200.0,
        handle: 9.0,
        handle_pressed: 12.0,
        preview_track: 32.0,
        preset_width: 64.0,
        preset_height: 56.0,
        preset_gap: 8.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        size: 180.0,
        handle: 6.0,
        handle_pressed: 8.0,
        preview_track: 24.0,
        preset_width: 56.0,
        preset_height: 48.0,
        preset_gap: 6.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        size: 200.0,
        handle: 6.0,
        handle_pressed: 8.0,
        preview_track: 28.0,
        preset_width: 60.0,
        preset_height: 52.0,
        preset_gap: 8.0,
    };
}

/// Tooltip box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipBoxMetrics {
    /// Space between the tooltip and its anchor.
    pub spacing: f32,
    /// Widest plain tooltip.
    pub plain_max_width: f32,
    /// Widest rich tooltip.
    pub rich_max_width: f32,
}

impl TooltipBoxMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        spacing: 4.0,
        plain_max_width: 200.0,
        rich_max_width: 320.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        spacing: 6.0,
        plain_max_width: 220.0,
        rich_max_width: 340.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        spacing: 4.0,
        plain_max_width: 200.0,
        rich_max_width: 300.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        spacing: 4.0,
        plain_max_width: 200.0,
        rich_max_width: 320.0,
    };
}

/// Diagnostic overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudMetrics {
    /// Width of the overlay.
    pub width: f32,
    /// Space between the overlay and the window edge.
    pub margin: f32,
    /// Padding of the overlay.
    pub padding: f32,
    /// Height of a spark line.
    pub spark_height: f32,
}

impl HudMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        width: 360.0,
        margin: 12.0,
        padding: 12.0,
        spark_height: 36.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        width: 360.0,
        margin: 16.0,
        padding: 14.0,
        spark_height: 36.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        width: 320.0,
        margin: 8.0,
        padding: 8.0,
        spark_height: 28.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        width: 340.0,
        margin: 12.0,
        padding: 12.0,
        spark_height: 32.0,
    };
}
