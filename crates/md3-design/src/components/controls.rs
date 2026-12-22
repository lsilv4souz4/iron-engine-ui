//! Sizes of the common controls: button, icon button, switch, checkbox and
//! radio.
//!
//! Each group carries the built-in values and the ones of the other visual
//! profiles as constants, and the functions layout, paint and hit testing
//! share, so the three never disagree about a size.

/// The common button (the default size): padding, icons and outline. The
/// larger and smaller sizes a button can ask for keep their own scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonBaseMetrics {
    /// Side padding with the label alone.
    pub padding: f32,
    /// Side padding with an icon beside the label.
    pub padding_with_icon: f32,
    /// Space above and below the label line that large text may not eat.
    pub text_padding: f32,
    /// Narrowest button.
    pub min_width: f32,
    /// Side of the icons beside the label.
    pub icon_size: f32,
    /// Space between an icon and the label.
    pub icon_gap: f32,
    /// Outline width of the outlined variant.
    pub outline_width: f32,
}

impl ButtonBaseMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        padding: 24.0,
        padding_with_icon: 16.0,
        text_padding: 10.0,
        min_width: 88.0,
        icon_size: 18.0,
        icon_gap: 8.0,
        outline_width: 1.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        padding: 20.0,
        padding_with_icon: 16.0,
        text_padding: 12.0,
        min_width: 64.0,
        icon_size: 18.0,
        icon_gap: 6.0,
        outline_width: 1.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        padding: 12.0,
        padding_with_icon: 10.0,
        text_padding: 6.0,
        min_width: 64.0,
        icon_size: 16.0,
        icon_gap: 6.0,
        outline_width: 1.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        padding: 16.0,
        padding_with_icon: 12.0,
        text_padding: 8.0,
        min_width: 64.0,
        icon_size: 16.0,
        icon_gap: 8.0,
        outline_width: 1.0,
    };
}

/// The common icon button (the default size): container and icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconButtonBaseMetrics {
    /// Height of the container, and its width at the default width class.
    pub size: f32,
    /// Width of the container at the narrow width class.
    pub narrow_width: f32,
    /// Width of the container at the wide width class.
    pub wide_width: f32,
    /// Side of the icon.
    pub icon_size: f32,
}

impl IconButtonBaseMetrics {
    /// The built-in look: a 40 dp container with a 24 dp icon.
    pub const MATERIAL3: Self = Self {
        size: 40.0,
        narrow_width: 32.0,
        wide_width: 52.0,
        icon_size: 24.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        size: 44.0,
        narrow_width: 36.0,
        wide_width: 56.0,
        icon_size: 22.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        size: 32.0,
        narrow_width: 28.0,
        wide_width: 40.0,
        icon_size: 20.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        size: 36.0,
        narrow_width: 28.0,
        wide_width: 44.0,
        icon_size: 20.0,
    };
}

/// Text field: the padding around the input line and the label above it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldMetrics {
    /// Space before and after the text, without icons.
    pub horizontal_padding: f32,
    /// Space above and below the input line that large text may not eat.
    pub vertical_padding: f32,
    /// Space between a label drawn above the field and the field.
    pub label_gap: f32,
}

impl FieldMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        horizontal_padding: 16.0,
        vertical_padding: 16.0,
        label_gap: 6.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        horizontal_padding: 14.0,
        vertical_padding: 12.0,
        label_gap: 6.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        horizontal_padding: 10.0,
        vertical_padding: 6.0,
        label_gap: 4.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        horizontal_padding: 12.0,
        vertical_padding: 8.0,
        label_gap: 6.0,
    };
}

/// One-time code field: the boxes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OtpMetrics {
    /// Width of a box.
    pub cell_width: f32,
    /// Height of a box (scaled with the text).
    pub cell_height: f32,
    /// Space between boxes.
    pub cell_gap: f32,
    /// Outline of the box that takes the next character.
    pub active_outline: f32,
}

impl OtpMetrics {
    /// The built-in look: 48 by 56 dp boxes, 8 dp apart.
    pub const MATERIAL3: Self = Self {
        cell_width: 48.0,
        cell_height: 56.0,
        cell_gap: 8.0,
        active_outline: 2.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        cell_width: 44.0,
        cell_height: 52.0,
        cell_gap: 10.0,
        active_outline: 2.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        cell_width: 36.0,
        cell_height: 40.0,
        cell_gap: 6.0,
        active_outline: 2.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        cell_width: 40.0,
        cell_height: 44.0,
        cell_gap: 8.0,
        active_outline: 1.5,
    };
}

/// Switch: track, thumb and the icon in the thumb.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwitchMetrics {
    /// Width of the track.
    pub track_width: f32,
    /// Height of the track.
    pub track_height: f32,
    /// Space between the track edge and the thumb at either end.
    pub track_padding: f32,
    /// Side of the thumb while off.
    pub thumb_off: f32,
    /// Side of the thumb while on.
    pub thumb_on: f32,
    /// Side of a thumb that carries an icon, in both states.
    pub thumb_with_icon: f32,
    /// Side of the icon in the thumb.
    pub icon_size: f32,
    /// Space between the text of a settings row and the track.
    pub row_gap: f32,
    /// Width of the outline of the track while off; 0 draws none.
    pub outline_width: f32,
}

impl SwitchMetrics {
    /// The built-in look: 52 by 32 dp, thumb 16 dp off and 24 dp on.
    pub const MATERIAL3: Self = Self {
        track_width: 52.0,
        track_height: 32.0,
        track_padding: 4.0,
        thumb_off: 16.0,
        thumb_on: 24.0,
        thumb_with_icon: 24.0,
        icon_size: 16.0,
        row_gap: 16.0,
        outline_width: 2.0,
    };
    /// `MD3Glass`: a wide thumb of one size that nearly fills the track.
    pub const GLASS: Self = Self {
        track_width: 51.0,
        track_height: 31.0,
        track_padding: 2.0,
        thumb_off: 27.0,
        thumb_on: 27.0,
        thumb_with_icon: 27.0,
        icon_size: 16.0,
        row_gap: 16.0,
        outline_width: 0.0,
    };
    /// `MD3Crisp`: a short track with a small thumb and a hairline.
    pub const CRISP: Self = Self {
        track_width: 40.0,
        track_height: 20.0,
        track_padding: 4.0,
        thumb_off: 12.0,
        thumb_on: 12.0,
        thumb_with_icon: 14.0,
        icon_size: 10.0,
        row_gap: 12.0,
        outline_width: 1.0,
    };
    /// `MD3Minimal`: a compact track with no outline.
    pub const MINIMAL: Self = Self {
        track_width: 44.0,
        track_height: 24.0,
        track_padding: 2.0,
        thumb_off: 20.0,
        thumb_on: 20.0,
        thumb_with_icon: 20.0,
        icon_size: 14.0,
        row_gap: 12.0,
        outline_width: 0.0,
    };

    /// Largest thumb the track holds.
    fn thumb_limit(&self) -> f32 {
        (self.track_height.min(self.track_width) - 2.0).max(1.0)
    }

    /// Side of the thumb at `position` (0 off, 1 on). A thumb with an icon
    /// and a thumb of fixed size keep one side in both states; no thumb is
    /// larger than the track holds.
    pub fn thumb_size(&self, position: f32, has_icon: bool, fixed: bool) -> f32 {
        let side = if has_icon {
            self.thumb_with_icon
        } else if fixed {
            self.thumb_on
        } else {
            self.thumb_off + position.clamp(0.0, 1.0) * (self.thumb_on - self.thumb_off)
        };
        side.min(self.thumb_limit()).max(1.0)
    }

    /// Padding between the track edge and a thumb of side `thumb`: the
    /// configured one, or less when the thumb needs the room.
    pub fn padding_for(&self, thumb: f32) -> f32 {
        self.track_padding
            .min((self.track_height - thumb) * 0.5)
            .max(0.0)
    }

    /// Left edge of a thumb of side `thumb` at `position` in a track that
    /// starts at `track_x` and is `track_width` wide.
    pub fn thumb_x(&self, track_x: f32, track_width: f32, position: f32, thumb: f32) -> f32 {
        let padding = self.padding_for(thumb);
        let travel = track_width - thumb - padding * 2.0;
        track_x + padding + travel * position.clamp(0.0, 1.0)
    }

    /// Side of the icon in a thumb of side `thumb`: the configured one,
    /// never touching the thumb edge.
    pub fn icon_side(&self, thumb: f32) -> f32 {
        self.icon_size.min(thumb - 4.0).max(1.0)
    }
}

/// Checkbox: the box, the layout box around it and the mark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckboxMetrics {
    /// Side of the box.
    pub box_size: f32,
    /// Side of the layout box of a bare checkbox (its pointer target).
    pub target: f32,
    /// Width of the outline of an empty box.
    pub outline_width: f32,
    /// Thickness of the check mark and of the indeterminate bar.
    pub mark_width: f32,
}

impl CheckboxMetrics {
    /// The built-in look: an 18 dp box in a 40 dp target.
    pub const MATERIAL3: Self = Self {
        box_size: 18.0,
        target: 40.0,
        outline_width: 2.0,
        mark_width: 1.6,
    };
    /// `MD3Glass`: a larger round mark.
    pub const GLASS: Self = Self {
        box_size: 22.0,
        target: 44.0,
        outline_width: 1.5,
        mark_width: 2.0,
    };
    /// `MD3Crisp`: a 20 dp box with a hairline.
    pub const CRISP: Self = Self {
        box_size: 20.0,
        target: 32.0,
        outline_width: 1.0,
        mark_width: 1.6,
    };
    /// `MD3Minimal`: a 16 dp box with a hairline.
    pub const MINIMAL: Self = Self {
        box_size: 16.0,
        target: 32.0,
        outline_width: 1.0,
        mark_width: 1.5,
    };

    /// Side of the box inside a layout box `width` by `height`.
    pub fn box_side(&self, width: f32, height: f32) -> f32 {
        width.min(height).min(self.box_size).max(0.0)
    }
}

/// Radio button: ring, dot, state layer and the space around the label.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadioMetrics {
    /// Diameter of the ring.
    pub ring: f32,
    /// Diameter of the dot of a selected radio.
    pub dot: f32,
    /// Diameter of the circular state layer.
    pub state_layer: f32,
    /// Space between the radio and its label.
    pub label_gap: f32,
    /// Space after the label.
    pub trailing_padding: f32,
    /// Width of the ring.
    pub outline_width: f32,
}

impl RadioMetrics {
    /// The built-in look: a 20 dp ring with a 10 dp dot.
    pub const MATERIAL3: Self = Self {
        ring: 20.0,
        dot: 10.0,
        state_layer: 40.0,
        label_gap: 4.0,
        trailing_padding: 12.0,
        outline_width: 2.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        ring: 22.0,
        dot: 10.0,
        state_layer: 44.0,
        label_gap: 8.0,
        trailing_padding: 12.0,
        outline_width: 1.5,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        ring: 20.0,
        dot: 10.0,
        state_layer: 32.0,
        label_gap: 4.0,
        trailing_padding: 8.0,
        outline_width: 1.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        ring: 16.0,
        dot: 8.0,
        state_layer: 32.0,
        label_gap: 4.0,
        trailing_padding: 8.0,
        outline_width: 1.0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [SwitchMetrics; 4] = [
        SwitchMetrics::MATERIAL3,
        SwitchMetrics::GLASS,
        SwitchMetrics::CRISP,
        SwitchMetrics::MINIMAL,
    ];

    #[test]
    fn the_thumb_stays_inside_the_track_in_every_profile() {
        for m in ALL {
            for has_icon in [false, true] {
                for fixed in [false, true] {
                    for position in [0.0, 0.5, 1.0] {
                        let thumb = m.thumb_size(position, has_icon, fixed);
                        assert!(thumb <= m.track_height, "{m:?}");
                        let x = m.thumb_x(10.0, m.track_width, position, thumb);
                        assert!(x >= 10.0 && x + thumb <= 10.0 + m.track_width, "{m:?}");
                        assert!(m.icon_side(thumb) < thumb);
                    }
                }
            }
        }
    }

    #[test]
    fn the_built_in_switch_keeps_its_sizes() {
        let m = SwitchMetrics::MATERIAL3;
        assert_eq!(m.thumb_size(0.0, false, false), 16.0);
        assert_eq!(m.thumb_size(1.0, false, false), 24.0);
        assert_eq!(m.thumb_size(0.0, true, false), 24.0);
        assert_eq!(m.thumb_x(0.0, 52.0, 0.0, 16.0), 4.0);
        assert_eq!(m.thumb_x(0.0, 52.0, 1.0, 24.0), 24.0);
        assert_eq!(m.icon_side(24.0), 16.0);
    }

    #[test]
    fn a_thumb_with_an_icon_fits_a_short_track() {
        // A 24 dp thumb asked of a 20 dp track.
        let m = SwitchMetrics {
            thumb_with_icon: 24.0,
            ..SwitchMetrics::CRISP
        };
        let thumb = m.thumb_size(1.0, true, true);
        assert_eq!(thumb, 18.0);
        assert_eq!(m.padding_for(thumb), 1.0);
    }

    #[test]
    fn the_box_never_leaves_its_layout_box() {
        for m in [
            CheckboxMetrics::MATERIAL3,
            CheckboxMetrics::GLASS,
            CheckboxMetrics::CRISP,
            CheckboxMetrics::MINIMAL,
        ] {
            assert_eq!(m.box_side(m.target, m.target), m.box_size);
            assert_eq!(m.box_side(12.0, 30.0), 12.0);
            assert!(m.target >= 24.0);
        }
    }
}
