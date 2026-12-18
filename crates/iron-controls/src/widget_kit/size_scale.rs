//! The Material 3 Expressive size scale shared by the button and the icon
//! button: one row per size with the container height, the corner roles of
//! the square and pressed shapes and the outline width. The values that
//! differ between the two (icon size, widths, padding, label) stay with
//! each control.
//!
//! Source: the Compose Material 3 tokens `ButtonXSmallTokens`,
//! `ButtonSmallTokens`, `ButtonMediumTokens`, `ButtonLargeTokens` and
//! `ButtonXLargeTokens` (androidx `compose/material3/.../tokens/`, read by
//! `ButtonDefaults.ExtraSmallContainerHeight` .. `ExtraLargeContainerHeight`):
//! `ContainerHeight` 32/40/56/96/136 dp, `ContainerShapeSquare`
//! CornerMedium/CornerMedium/CornerLarge/CornerExtraLarge/CornerExtraLarge,
//! `PressedContainerShape` CornerSmall/CornerSmall/CornerMedium/CornerLarge/CornerLarge,
//! `OutlinedOutlineWidth` 1/1/1/2/3 dp. The icon button tokens of M3
//! Expressive use the same heights, shapes and outlines.

use md3_design::tokens::CornerRole;

/// One step of the size scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizeStep {
    /// Container height, in dp.
    pub container_height: f32,
    /// Corner role of the square shape.
    pub square_corner: CornerRole,
    /// Corner role while pressed.
    pub pressed_corner: CornerRole,
    /// Outline width, in dp.
    pub outline_width: f32,
}

/// The five steps, from extra small to extra large.
pub const SIZE_SCALE: [SizeStep; 5] = [
    SizeStep {
        container_height: 32.0,
        square_corner: CornerRole::Medium,
        pressed_corner: CornerRole::Small,
        outline_width: 1.0,
    },
    SizeStep {
        container_height: 40.0,
        square_corner: CornerRole::Medium,
        pressed_corner: CornerRole::Small,
        outline_width: 1.0,
    },
    SizeStep {
        container_height: 56.0,
        square_corner: CornerRole::Large,
        pressed_corner: CornerRole::Medium,
        outline_width: 1.0,
    },
    SizeStep {
        container_height: 96.0,
        square_corner: CornerRole::ExtraLarge,
        pressed_corner: CornerRole::Large,
        outline_width: 2.0,
    },
    SizeStep {
        container_height: 136.0,
        square_corner: CornerRole::ExtraLarge,
        pressed_corner: CornerRole::Large,
        outline_width: 3.0,
    },
];

/// The step at `index` (0 extra small .. 4 extra large; larger indices
/// give the last step).
pub fn step(index: usize) -> SizeStep {
    let [.., last] = SIZE_SCALE;
    SIZE_SCALE.get(index).copied().unwrap_or(last)
}
