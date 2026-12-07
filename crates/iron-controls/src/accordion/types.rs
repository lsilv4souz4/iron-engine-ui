//! Constants, appearance and actions of the accordion header.

use super::*;

/// Icon and chevron size, in dp.
pub(super) const ICON_DP: f32 = 24.0;
/// Horizontal inset of the header content, in dp.
pub(super) const INSET_DP: f32 = 16.0;
/// Rest threshold of the expansion springs (fraction of the full motion).
pub(super) const SPRING_REST: f32 = 0.001;

/// Visual family of an expandable section. Each component picks one; the
/// motion, layout and semantics are shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpansionLook {
    /// Accordion item: list-item header, divider between items.
    ListItem,
    /// Disclosure: compact header with a leading chevron.
    Disclosure,
    /// Panel: `surface_container` surface with a title bar.
    Panel,
    /// Fieldset: outline with the legend on its top edge.
    Fieldset,
    /// Expansion panel: elevated card.
    Card,
}

impl ExpansionLook {
    pub(super) fn title_role(self) -> TypeRole {
        match self {
            Self::Disclosure => TypeRole::LabelLarge,
            Self::Fieldset => TypeRole::TitleSmall,
            _ => TypeRole::TitleMedium,
        }
    }

    /// Header height: the MD3 row height for the density, grown with the text.
    pub(super) fn header_height(self, m: &UiMetrics, two_line: bool) -> f32 {
        let adjust = m.density().vertical_adjustment();
        let title = m.type_style(self.title_role()).line_height;
        let support = if two_line {
            m.type_style(TypeRole::BodyMedium).line_height
        } else {
            0.0
        };
        let (base, pad) = match self {
            Self::ListItem if two_line => (72.0, 16.0),
            Self::ListItem => (56.0, 16.0),
            Self::Disclosure => (48.0, 12.0),
            Self::Panel => (56.0, 16.0),
            Self::Fieldset => (40.0, 8.0),
            Self::Card if two_line => (80.0, 24.0),
            Self::Card => (64.0, 24.0),
        };
        (base + adjust).max(title + support + pad)
    }

    /// Body padding: top, right, bottom, left.
    pub(super) fn body_padding(self) -> [f32; 4] {
        match self {
            Self::ListItem | Self::Panel => [0.0, 16.0, 16.0, 16.0],
            Self::Disclosure => [0.0, 0.0, 8.0, 44.0],
            Self::Fieldset => [4.0, 16.0, 16.0, 16.0],
            Self::Card => [0.0, 24.0, 24.0, 24.0],
        }
    }

    /// Style slot of the surface and of the header state layer.
    pub(super) fn slot(self) -> md3_design::app_style::StyleSlot {
        use md3_design::app_style::StyleSlot;
        match self {
            Self::ListItem => StyleSlot::AccordionListItem,
            Self::Disclosure => StyleSlot::AccordionDisclosure,
            Self::Panel => StyleSlot::AccordionPanel,
            Self::Fieldset => StyleSlot::CardOutlined,
            Self::Card => StyleSlot::Card,
        }
    }

    /// `resolved`, the resolution of [`Self::slot`], with what the look
    /// adds by its structure: a fieldset is an outlined card with no fill.
    /// It is applied after the resolution, so it is not a local patch that the
    /// accessibility filter could drop.
    pub(super) fn shaped(
        self,
        mut resolved: md3_design::app_style::ResolvedSlot,
    ) -> md3_design::app_style::ResolvedSlot {
        if self == Self::Fieldset {
            resolved.fill = md3_design::color::Argb::TRANSPARENT;
        }
        resolved
    }
}

/// What a header asks its section (or the accordion) to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderAction {
    Toggle,
    Key(KeyCode),
}
