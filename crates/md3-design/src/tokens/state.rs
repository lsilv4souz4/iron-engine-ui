//! MD3 State Layer Opacities

#[derive(Debug, Clone, Copy, PartialEq)]
/// State layer opacities per interaction.
pub struct StateLayerOpacity {
    /// Opacity on hover.
    pub hover: f32,
    /// Opacity on focus.
    pub focus: f32,
    /// Opacity on press.
    pub press: f32,
    /// Opacity on drag.
    pub drag: f32,
    /// Disabled container opacity.
    pub disabled_container: f32,
    /// Disabled content opacity.
    pub disabled_content: f32,
}

impl Default for StateLayerOpacity {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl StateLayerOpacity {
    /// Each opacity in 0..=1; a value that is not finite takes the Material 3
    /// baseline. Every entry point of the theme applies it, so a NaN can
    /// never make two equal settings compare different (and redraw forever).
    pub fn sanitized(self) -> Self {
        let fix = |v: f32, baseline: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                baseline
            }
        };
        let d = Self::DEFAULT;
        Self {
            hover: fix(self.hover, d.hover),
            focus: fix(self.focus, d.focus),
            press: fix(self.press, d.press),
            drag: fix(self.drag, d.drag),
            disabled_container: fix(self.disabled_container, d.disabled_container),
            disabled_content: fix(self.disabled_content, d.disabled_content),
        }
    }

    /// Material 3 baseline opacities (the same values as the constants below).
    pub const DEFAULT: Self = Self {
        hover: Self::HOVER,
        focus: Self::FOCUS,
        press: Self::PRESS,
        drag: Self::DRAG,
        disabled_container: Self::DISABLED_CONTAINER,
        disabled_content: Self::DISABLED_CONTENT,
    };

    /// Opacity of the interaction layer: press over focus over hover, none
    /// when idle or disabled (disabled controls show no state layer).
    pub fn interaction(&self, disabled: bool, pressed: bool, focused: bool, hovered: bool) -> f32 {
        if disabled {
            0.0
        } else if pressed {
            self.press
        } else if focused {
            self.focus
        } else if hovered {
            self.hover
        } else {
            0.0
        }
    }

    /// State layer opacity on hover.
    pub const HOVER: f32 = 0.08;
    /// State layer opacity on focus.
    pub const FOCUS: f32 = 0.10;
    /// State layer opacity on press.
    pub const PRESS: f32 = 0.10;
    /// State layer opacity on drag.
    pub const DRAG: f32 = 0.16;
    /// Disabled container opacity.
    pub const DISABLED_CONTAINER: f32 = 0.12;
    /// Disabled content opacity.
    pub const DISABLED_CONTENT: f32 = 0.38;
}
