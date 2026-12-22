//! Implementation of `Md3Card`: construction and configuration.

use super::*;

impl Md3Card {
    /// Creates a card with the given variant.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(variant: CardVariant) -> Self {
        Self {
            variant,
            ..Default::default()
        }
    }

    with_id_builder!();

    /// Container color by theme role, read at paint time so the card follows
    /// light/dark and contrast changes (for example
    /// `ColorRole::SurfaceContainer`). Precedence of the card fill:
    /// `with_bg_color`, then this role, then a fill given to `with_style`,
    /// then the slot (the same order as `Md3Surface::bg_color`). The role and the color pass the accessibility filter like any
    /// local fill: under high contrast or forced colors they are ignored.
    pub fn with_color_role(mut self, role: md3_design::ColorRole) -> Self {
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
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.layout = Some(style);
        self
    }

    /// A static themed container (background by theme role, rounded
    /// corners, children, no hover lift): the "div with background" of the
    /// library. Example: `Md3Card::surface(ColorRole::SurfaceContainerHigh)`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn surface(role: md3_design::ColorRole) -> Self {
        Self::new(CardVariant::Filled)
            .with_color_role(role)
            .with_hover_lift(false)
    }

    /// Padding on every side, in dp, over the layout in use (the
    /// default anatomy or the one given to [`Md3Card::with_layout_style`]).
    pub fn with_padding(mut self, padding: f32) -> Self {
        let style = self.layout_style().with_padding_all(padding.max(0.0));
        self.layout = Some(style);
        self
    }

    /// Gap between children, in dp, over the layout in use.
    pub fn with_gap(mut self, gap: f32) -> Self {
        let style = self.layout_style().with_gap(gap.max(0.0));
        self.layout = Some(style);
        self
    }

    iron_controls::style_override_builders!();

    /// Explicit container color; wins over the color role, a fill given to
    /// `with_style` and the slot fill. Ignored under high contrast and
    /// forced colors.
    pub fn with_bg_color(mut self, color: Argb) -> Self {
        self.bg_color_override = Some(color);
        self
    }

    /// Visual variant of the card.
    pub fn variant(&self) -> CardVariant {
        self.variant
    }

    /// Whether the pointer is over the card.
    pub fn is_hovered(&self) -> bool {
        self.is_hovered
    }

    /// The interaction state the style follows: the card is a surface, so
    /// only the pointer over it counts.
    pub(super) fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        md3_design::app_style::InteractionState::REST.hovered(self.is_hovered)
    }

    /// Whether the card follows the pointer: for the hover lift, or for a
    /// state style of the theme or of this instance. A static surface (no
    /// hover lift) with no state style stays still.
    pub(super) fn tracks_hover(&self) -> bool {
        self.hover_lift || self.fade.is_styled() || !self.style.states.is_empty()
    }

    /// Sets the hover state (the card also tracks the pointer itself).
    pub fn set_hovered(&mut self, hovered: bool) {
        if self.is_hovered != hovered {
            self.is_hovered = hovered;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Whether hovering raises the elevation (default `true`). A card used
    /// as a static surface turns it off: hover then changes nothing.
    pub fn with_hover_lift(mut self, lift: bool) -> Self {
        self.hover_lift = lift;
        self
    }

    /// Layout in use: the one given to [`Md3Card::with_layout_style`], or the
    /// default anatomy.
    pub fn layout_style(&self) -> FlexDivStyle {
        self.layout.clone().unwrap_or_else(|| self.flex_style())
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

    /// The style slot of the variant.
    pub(crate) fn style_slot(&self) -> md3_design::app_style::StyleSlot {
        use md3_design::app_style::StyleSlot;
        match self.variant {
            CardVariant::Elevated => StyleSlot::Card,
            CardVariant::Filled => StyleSlot::CardFilled,
            CardVariant::Outlined => StyleSlot::CardOutlined,
        }
    }

    /// The slot of the variant resolved against `theme` for a card `height`
    /// dp tall, with the style of the instance, the hover step, the
    /// explicit container color (`with_bg_color`, then the color role) and
    /// the style of the interaction state applied.
    pub(crate) fn resolved(
        &self,
        theme: &ThemeManager,
        height: f32,
    ) -> md3_design::app_style::ResolvedSlot {
        use iron_controls::widget_kit::style::resolve;
        let mut local = self.style;
        // The escape colors enter as a local fill (accessibility filter,
        // `on_fill` of the painted color) and beat a `with_style` fill.
        let escape = self
            .bg_color_override
            .or_else(|| self.color_role.map(|role| role.color(theme.scheme())));
        if let Some(color) = escape {
            local = local.fill_color(color);
        }
        if self.hover_lift && self.is_hovered {
            let base = resolve(theme, self.style_slot(), &local, height).elevation;
            local.elevation = Some(base.raise(1));
        }
        let mut resolved = resolve(theme, self.style_slot(), &local, height);
        self.fade
            .mix(theme, self.style_slot(), &self.style, height, || {
                self.interaction_state()
            })
            .apply(&mut resolved);
        resolved
    }

    /// Container color the card paints with `theme`: the explicit color, the
    /// color role, or the fill of the slot of the variant.
    pub fn container_color(&self, theme: &ThemeManager) -> Argb {
        self.resolved(theme, 0.0).fill
    }

    /// Elevation of the variant and state: the theme's base level, raised
    /// one step while hovered.
    pub fn resolve_elevation(&self, theme: &ThemeManager) -> Elevation {
        self.resolved(theme, 0.0).elevation
    }
}
