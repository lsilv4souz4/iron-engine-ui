//! Style of one component instance: the theme decides, an explicit setter
//! overrides.
//!
//! Resolution order: built-in table < group patch < slot patch (all in the
//! theme) < enclosing `ThemeScope`s (they derive the theme) < the
//! [`StyleOverride`] of the instance, all inside
//! [`ThemeManager::slot_with`], with the accessibility filter last. A
//! component names its [`StyleSlot`] and calls [`resolve`]; it keeps no
//! corner, fill, border, material or elevation of its own.

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::FocusRing;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::{BorderRole, FillPolicy, MaterialKind, ResolvedSlot, StyleSlot};
use md3_design::color::Argb;
use md3_design::tokens::{CornerRole, Elevation};

pub use md3_design::app_style::StyleOverride;

/// What `slot` paints for a component `height` dp tall, with `local` applied.
/// A thin pass to [`ThemeManager::slot_with`]: the theme merges the patch with
/// the slot's sides, the text direction and the accessibility filter.
pub fn resolve(
    theme: &ThemeManager,
    slot: StyleSlot,
    local: &StyleOverride,
    height: f32,
) -> ResolvedSlot {
    theme.slot_with(slot, height, local)
}

/// The four radii of a corner `role` for a box `height` dp tall, from the
/// theme scale: for shapes that have a corner role but no surface slot.
pub fn corners(theme: &ThemeManager, role: CornerRole, height: f32) -> [f32; 4] {
    [theme.tokens().shape.radius(role, height); 4]
}

pub use iron_engine_core::scene::surface::{paint_surface, themed_surface};

/// Which parts of a resolved slot the theme or the instance moved away from
/// the built-in table of the slot, compared under the same accessibility
/// filter (so reduced transparency turning a glass slot solid is not a move).
/// A component whose variant chooses the colors ([`FillPolicy::Variant`])
/// keeps its variant table for the parts that stayed put and reads the slot
/// for the ones that moved; a slot with [`FillPolicy::Role`] always reads the
/// slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotMoved {
    /// The fill color differs from the built-in one.
    pub fill: bool,
    /// The material differs from the built-in one.
    pub material: bool,
    /// The border color or width differs from the built-in one.
    pub border: bool,
    /// The elevation level differs from the built-in one.
    pub elevation: bool,
}

impl SlotMoved {
    const NONE: Self = Self {
        fill: false,
        material: false,
        border: false,
        elevation: false,
    };
}

/// [`SlotMoved`] of `r`, the resolution of `slot`.
pub fn moved(theme: &ThemeManager, slot: StyleSlot, r: &ResolvedSlot) -> SlotMoved {
    if r.fill_policy == FillPolicy::Role {
        return SlotMoved {
            fill: true,
            material: true,
            border: true,
            elevation: true,
        };
    }
    let scheme = theme.scheme();
    let base = slot.builtin().surface;
    let base_material = if theme.style_filter().solid && base.material.is_glass() {
        MaterialKind::Solid
    } else {
        base.material
    };
    let base_border = (base.border_width > 0.0 && base.border != BorderRole::Transparent)
        .then(|| (base.border.color(scheme), base.border_width));
    SlotMoved {
        fill: r.fill != base.fill.color(scheme),
        material: r.material != base_material,
        border: r.border != base_border,
        elevation: r.elevation != base.elevation,
    }
}

/// How a component with a variant table stands when [`with_variant`] merges
/// the table with the slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariantMode {
    /// Enabled and in its resting look: whatever the theme or the instance
    /// moved in the slot wins over the table.
    Resting,
    /// Enabled but the fill carries a state (selected, on, checked, error):
    /// the variant's fill stays, so the state still reads; the border and the
    /// elevation still follow the slot when moved.
    State,
    /// Disabled: keeps the variant look.
    Disabled,
}

impl VariantMode {
    /// [`Self::Disabled`] when `disabled`, else [`Self::State`] when `state`,
    /// else [`Self::Resting`].
    pub fn of(disabled: bool, state: bool) -> Self {
        if disabled {
            Self::Disabled
        } else if state {
            Self::State
        } else {
            Self::Resting
        }
    }
}

/// `r`, the resolution of `slot` for a component whose variant chooses the
/// colors: the variant's `fill`, `border` and `elevation` (`None` keeps the
/// slot's) stand for whatever the theme or the instance left in place, and the
/// slot's own values win for what they moved, as `mode` allows. The returned
/// [`SlotMoved`] says what the slot decided, so the caller takes the content
/// color from `r.on_fill` only when `fill` is set (the fill actually painted
/// is the slot's).
pub fn with_variant(
    theme: &ThemeManager,
    slot: StyleSlot,
    r: &ResolvedSlot,
    mode: VariantMode,
    fill: Argb,
    border: Option<(Argb, f32)>,
    elevation: Option<Elevation>,
) -> (ResolvedSlot, SlotMoved) {
    let mut m = moved(theme, slot, r);
    match mode {
        VariantMode::Resting => {}
        VariantMode::State => m.fill = false,
        VariantMode::Disabled => m = SlotMoved::NONE,
    }
    let mut out = *r;
    if !m.fill {
        out.fill = fill;
    }
    if !m.border {
        out.border = border;
    }
    if !m.elevation {
        out.elevation = elevation.unwrap_or(r.elevation);
    }
    (out, m)
}

/// The container a component computes by itself, from its own variant table
/// and geometry, for a component whose slot has no resting table behind it.
/// [`Self::styled`] lets the theme, the instance and the interaction state
/// change it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnLook {
    /// Fill color.
    pub fill: Argb,
    /// Border color and width in dp.
    pub border: Option<(Argb, f32)>,
    /// Elevation level.
    pub elevation: Elevation,
    /// Corner radii in dp.
    pub radii: [f32; 4],
    /// Text and icon color.
    pub content: Argb,
}

impl OwnLook {
    /// A look with no border and no elevation.
    pub fn flat(fill: Argb, radii: [f32; 4], content: Argb) -> Self {
        Self {
            fill,
            border: None,
            elevation: Elevation::default(),
            radii,
            content,
        }
    }

    /// Whether the look has an elevation above the ground level.
    pub fn is_raised(&self) -> bool {
        self.elevation != Elevation::default()
    }

    /// Whether the look shows a fill or a border.
    pub fn is_visible(&self) -> bool {
        self.fill.a() > 0 || self.border.is_some_and(|(c, w)| c.a() > 0 && w > 0.0)
    }

    /// The primitive of this look on `rect`: fill, border, corners, and the
    /// shadow when it is raised.
    pub fn shape(&self, rect: LayoutRect, clip: LayoutRect) -> GpuPrimitiveInstance {
        let (border, width) = self.border.unwrap_or((Argb::TRANSPARENT, 0.0));
        let out = GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: self.radii,
            bg_color: self.fill.to_linear_f32_rgba(),
            border_color: border.to_linear_f32_rgba(),
            notch_data: [0.0, 0.0, if border.a() == 0 { 0.0 } else { width }, 0.0],
            ..Default::default()
        };
        if self.is_raised() {
            out.with_elevation(self.elevation)
        } else {
            out
        }
    }

    /// This look with the instance's `local` style and the state `mix` on
    /// top, for a box `height` dp tall.
    ///
    /// The theme's resting entry for `slot` is not read: the component's own
    /// values are its resting look, so a theme that patches a group changes
    /// nothing here. What `local` sets at rest replaces the component's value
    /// as `mode` allows (as in [`with_variant`]): the fill, with the content
    /// color that reads over it, the border, the elevation and the corners.
    /// With nothing set the look comes back as it went in, after two tests.
    #[inline]
    pub fn styled(
        self,
        theme: &ThemeManager,
        slot: StyleSlot,
        local: &StyleOverride,
        mode: VariantMode,
        height: f32,
        mix: &super::state_fade::StateMix,
    ) -> Self {
        if mix.is_empty() && local.rest_is_empty() {
            return self;
        }
        self.styled_slow(theme, slot, local, mode, height, mix)
    }

    fn styled_slow(
        mut self,
        theme: &ThemeManager,
        slot: StyleSlot,
        local: &StyleOverride,
        mode: VariantMode,
        height: f32,
        mix: &super::state_fade::StateMix,
    ) -> Self {
        if !local.rest_is_empty() && mode != VariantMode::Disabled {
            // What the instance moved, after the accessibility filter: the
            // difference between the slot with and without it.
            let with = resolve(theme, slot, local, height);
            let base = theme.slot(slot, height);
            if with.fill != base.fill && mode == VariantMode::Resting {
                self.fill = with.fill;
                self.content = with.on_fill;
            }
            if with.border != base.border {
                self.border = with.border;
            }
            if with.elevation != base.elevation {
                self.elevation = with.elevation;
            }
            if with.radii != base.radii {
                self.radii = with.radii.to_array();
            }
        }
        mix.over(self)
    }
}

/// Keyboard focus ring that follows the corners `slot` paints for this
/// instance: the same resolution as the paint, so a themed or local corner
/// moves the ring too.
pub fn focus_ring(
    theme: &ThemeManager,
    rect: LayoutRect,
    slot: StyleSlot,
    local: &StyleOverride,
) -> FocusRing {
    FocusRing::Shape {
        rect,
        radii: resolve(theme, slot, local, rect.height).radii.to_array(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use md3_design::app_style::BorderRole;
    use md3_design::tokens::CornerRadius4;

    #[test]
    fn theme_value_then_override() {
        let mut theme = ThemeManager::default();
        let base = resolve(&theme, StyleSlot::Card, &StyleOverride::NONE, 80.0);
        assert_eq!(base.radii.to_array(), [12.0; 4]);
        theme.set_corner(CornerRole::Medium, 20.0);
        assert_eq!(
            resolve(&theme, StyleSlot::Card, &StyleOverride::NONE, 80.0)
                .radii
                .to_array(),
            [20.0; 4]
        );
        let local = StyleOverride {
            radii: Some(CornerRadius4::all(3.0)),
            ..StyleOverride::NONE
        };
        assert_eq!(
            resolve(&theme, StyleSlot::Card, &local, 80.0)
                .radii
                .to_array(),
            [3.0; 4]
        );
        let local = StyleOverride {
            corner: Some(CornerRole::Small),
            border: Some((BorderRole::Outline, 2.0)),
            ..StyleOverride::NONE
        };
        let r = resolve(&theme, StyleSlot::Card, &local, 80.0);
        assert_eq!(r.radii.to_array(), [8.0; 4]);
        assert_eq!(r.border.map(|b| b.1), Some(2.0));
    }

    #[test]
    fn surface_carries_border_and_fade() {
        let theme = ThemeManager::default();
        let r = resolve(&theme, StyleSlot::CardOutlined, &StyleOverride::NONE, 80.0);
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 80.0);
        let p = paint_surface(&theme, &r, rect, rect, 0.5);
        assert_eq!(p.border_width(), 1.0);
        assert!((p.bg_color[3] - 0.5).abs() < 1e-6);
    }
}
