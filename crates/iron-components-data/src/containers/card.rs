//! MD3 card (`Md3Card`) and its variant (`CardVariant`).

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Visual variant of the card.
pub enum CardVariant {
    #[default]
    /// Elevated card.
    Elevated,
    /// Filled card.
    Filled,
    /// Outlined card.
    Outlined,
}

/// MD3 card with the 3 official variants.
#[derive(Debug)]
pub struct Md3Card {
    /// Overriding background color, if set (passes the accessibility filter;
    /// it wins over a `with_style` fill, like `Md3Surface::bg_color`).
    pub(super) bg_color_override: Option<Argb>,
    /// Widget identifier.
    pub(super) id: WidgetId,
    /// Visual variant of the card.
    pub(super) variant: CardVariant,
    /// Whether the pointer is over the card.
    pub(super) is_hovered: bool,
    /// Per-instance changes over the slot of the variant (corner, fill,
    /// border, material, elevation).
    pub(super) style: iron_controls::widget_kit::style::StyleOverride,
    /// Style of the current interaction state, and the change between states.
    pub(super) fade: iron_controls::widget_kit::state_fade::StateFade,
    /// Children of the card.
    pub(super) children: Vec<Box<dyn Widget>>,
    pub(super) child_node_ids: Vec<NodeId>,
    /// Retained layout and tick scheduling state.
    pub(super) retained: RetainedContainer,
    /// Container color read from the scheme at paint time (follows theme
    /// changes); `bg_color_override` still wins when set.
    pub(super) color_role: Option<md3_design::ColorRole>,
    /// Layout of the card's own box; `None` keeps [`Md3Card::flex_style`].
    pub(super) layout: Option<FlexDivStyle>,
    /// Hover raises the elevation (default). Off for cards used as static
    /// surfaces (app bars, panels), so the pointer costs no frame there.
    pub(super) hover_lift: bool,
    /// Box style over the card's own paint (see
    /// [`Md3Card::with_box_style`]).
    pub(super) box_style: Option<Box<iron_engine_core::scene::BoxStyle>>,
}

impl PartialEq for Md3Card {
    fn eq(&self, other: &Self) -> bool {
        self.variant == other.variant
            && self.bg_color_override == other.bg_color_override
            && self.color_role == other.color_role
            && self.is_hovered == other.is_hovered
            && self.style == other.style
            && self.box_style == other.box_style
    }
}

impl Clone for Md3Card {
    fn clone(&self) -> Self {
        Self {
            bg_color_override: self.bg_color_override,
            id: WidgetId::next(),
            variant: self.variant,
            is_hovered: self.is_hovered,
            style: self.style,
            fade: Default::default(),
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
            color_role: self.color_role,
            layout: self.layout.clone(),
            hover_lift: self.hover_lift,
            box_style: self.box_style.clone(),
        }
    }
}

impl Default for Md3Card {
    fn default() -> Self {
        Self {
            bg_color_override: None,
            id: WidgetId::next(),
            variant: CardVariant::Elevated,
            is_hovered: false,
            style: Default::default(),
            fade: Default::default(),
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
            color_role: None,
            layout: None,
            hover_lift: true,
            box_style: None,
        }
    }
}
