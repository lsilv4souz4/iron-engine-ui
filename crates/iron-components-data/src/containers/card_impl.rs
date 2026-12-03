//! Implementation of `Md3Card`: construction and configuration.

use super::*;

impl Md3Card {
    /// Creates a card with the given variant.
    pub fn new(variant: CardVariant) -> Self {
        Self {
            variant,
            ..Default::default()
        }
    }

    with_id_builder!();

    /// Container color by theme role, read at paint time so the card follows
    /// light/dark and contrast changes (for example
    /// `|s| s.surface_container`). An explicit `bg_color_override` wins.
    pub fn with_color_role(mut self, role: fn(&md3_design::color::DynamicScheme) -> Argb) -> Self {
        self.color_role = Some(role);
        self
    }

    /// Styles the card's box — layered backgrounds and gradients,
    /// border style, corner radii, box shadows (which replace the MD3
    /// elevation) — and applies the style's subtree effects (filters, blend
    /// mode, mask, opacity) to the card and its children. What the style
    /// leaves unset keeps the card's own look.
    pub fn with_box_style(mut self, style: iron_engine_core::scene::BoxStyle) -> Self {
        self.box_style = Some(Box::new(style));
        self
    }

    /// Replaces the layout of the card's box (padding, direction, size,
    /// alignment); without it the card uses [`Md3Card::flex_style`].
    pub fn with_style(mut self, style: FlexDivStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// A static themed container (background by theme role, rounded
    /// corners, children, no hover lift): the "div with background" of the
    /// library. Example: `Md3Card::surface(|s| s.surface_container_high)`.
    pub fn surface(role: fn(&md3_design::color::DynamicScheme) -> Argb) -> Self {
        Self::new(CardVariant::Filled)
            .with_color_role(role)
            .with_hover_lift(false)
    }

    /// Padding on every side, in dp, over the layout in use (the
    /// default anatomy or the one given to [`Md3Card::with_style`]).
    pub fn with_padding(mut self, padding: f32) -> Self {
        let style = self.layout_style().with_padding_all(padding.max(0.0));
        self.style = Some(style);
        self
    }

    /// Gap between children, in dp, over the layout in use.
    pub fn with_gap(mut self, gap: f32) -> Self {
        let style = self.layout_style().with_gap(gap.max(0.0));
        self.style = Some(style);
        self
    }

    /// Container color the card paints with `theme`: the override, the
    /// color role, or the variant's default role.
    pub fn container_color(&self, theme: &ThemeManager) -> Argb {
        let s = theme.scheme();
        self.bg_color_override
            .unwrap_or(match (self.color_role, self.variant) {
                (Some(role), _) => role(s),
                (None, CardVariant::Elevated) => s.surface_container_low,
                (None, CardVariant::Filled) => s.surface_container_highest,
                (None, CardVariant::Outlined) => s.surface,
            })
    }

    /// The same radius on every corner.
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radii = CornerRadius4::all(radius.max(0.0));
        self
    }

    /// Whether hovering raises the elevation (default `true`). A card used
    /// as a static surface turns it off: hover then changes nothing.
    pub fn with_hover_lift(mut self, lift: bool) -> Self {
        self.hover_lift = lift;
        self
    }

    /// Layout in use: the one given to [`Md3Card::with_style`], or the
    /// default anatomy.
    pub fn layout_style(&self) -> FlexDivStyle {
        self.style.clone().unwrap_or_else(|| self.flex_style())
    }

    /// Adds a child to the card (builder).
    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.children.push(Box::new(child));
        self
    }

    /// Adds a child to the card.
    pub fn add_child(&mut self, child: impl Widget + 'static) {
        self.children.push(Box::new(child));
        self.retained.mark(Dirty::LAYOUT);
    }

    /// Adds an already boxed child to the card.
    pub fn add_child_box(&mut self, child: Box<dyn Widget>) {
        self.children.push(child);
        self.retained.mark(Dirty::LAYOUT);
    }

    /// Internal anatomy of the card as a column: [header_row, media_box, body_col, actions_row]
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::col()
            .with_width(iron_engine_core::css::values::CssValue::Percent(100.0))
            .with_height(iron_engine_core::css::values::CssValue::Percent(100.0))
            .with_flex_grow(1.0)
            .with_padding_all(16.0)
            .with_gap(12.0)
    }

    /// Resolves the elevation according to the variant and state.
    pub fn resolve_elevation(&self) -> Elevation {
        if !self.hover_lift {
            return match self.variant {
                CardVariant::Elevated => Elevation::Level1,
                CardVariant::Filled | CardVariant::Outlined => Elevation::Level0,
            };
        }
        match self.variant {
            CardVariant::Elevated => {
                if self.is_hovered {
                    Elevation::Level2
                } else {
                    Elevation::Level1
                }
            }
            CardVariant::Filled => {
                if self.is_hovered {
                    Elevation::Level1
                } else {
                    Elevation::Level0
                }
            }
            CardVariant::Outlined => {
                if self.is_hovered {
                    Elevation::Level1
                } else {
                    Elevation::Level0
                }
            }
        }
    }
}
