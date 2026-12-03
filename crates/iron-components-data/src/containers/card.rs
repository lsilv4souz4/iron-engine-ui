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
    /// Overriding background color, if set.
    pub bg_color_override: Option<Argb>,
    /// Widget identifier.
    pub id: WidgetId,
    /// Visual variant of the card.
    pub variant: CardVariant,
    /// Whether the pointer is over the card.
    pub is_hovered: bool,
    /// Corner radius of the card.
    pub corner_radii: CornerRadius4,
    /// Children of the card.
    pub children: Vec<Box<dyn Widget>>,
    pub(super) child_node_ids: Vec<NodeId>,
    /// Retained layout and tick scheduling state.
    pub(super) retained: RetainedContainer,
    /// Container color read from the scheme at paint time (follows theme
    /// changes); `bg_color_override` still wins when set.
    pub(super) color_role: Option<fn(&md3_design::color::DynamicScheme) -> Argb>,
    /// Layout of the card's own box; `None` keeps [`Md3Card::flex_style`].
    pub(super) style: Option<FlexDivStyle>,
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
            && self.is_hovered == other.is_hovered
            && self.corner_radii == other.corner_radii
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
            corner_radii: self.corner_radii,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
            color_role: self.color_role,
            style: self.style.clone(),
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
            corner_radii: CornerRadius4::all(12.0),
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
            color_role: None,
            style: None,
            hover_lift: true,
            box_style: None,
        }
    }
}
