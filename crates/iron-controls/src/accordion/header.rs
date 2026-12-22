//! Structure and construction of a section header (`ExpansionHeader`).

use super::*;

/// Header of an expandable section: a focusable button (when it toggles)
/// painted as a list item, with optional action widgets on the right.
#[derive(Debug)]
pub(crate) struct ExpansionHeader {
    pub(super) id: WidgetId,
    pub(super) look: ExpansionLook,
    pub(super) title: String,
    pub(super) supporting: Option<String>,
    pub(super) leading: Option<char>,
    pub(super) toggleable: bool,
    pub(super) disabled: bool,
    pub(super) in_group: bool,
    pub(super) expanded: bool,
    /// Chevron spring value: 0 collapsed, 1 expanded (may overshoot).
    pub(super) chevron: f32,
    pub(super) controls: WidgetId,
    pub(super) state: StateLayer,
    pub(super) pending: Option<HeaderAction>,
    pub(super) metrics: UiMetrics,
    pub(super) actions: Vec<Box<dyn Widget>>,
    pub(super) child_nodes: Vec<NodeId>,
    /// Offset from the header's left edge where the actions start.
    pub(super) actions_left: Cell<f32>,
    pub(super) retained: RetainedContainer,
}

impl ExpansionHeader {
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn new(look: ExpansionLook, title: String, controls: WidgetId) -> Self {
        Self {
            id: WidgetId::next(),
            look,
            title,
            supporting: None,
            leading: None,
            toggleable: true,
            disabled: false,
            in_group: false,
            expanded: false,
            chevron: 0.0,
            controls,
            state: StateLayer::default(),
            pending: None,
            metrics: UiMetrics::default(),
            actions: Vec::new(),
            child_nodes: Vec::new(),
            actions_left: Cell::new(f32::MAX),
            retained: RetainedContainer::new(),
        }
    }

    pub(super) fn interactive(&self) -> bool {
        self.toggleable && !self.disabled
    }

    /// The slot whose state patches style this header, with `selected`
    /// standing for expanded: the accordion's own slot of the look. A header
    /// that does not toggle has no interaction state, and the fieldset and
    /// card looks borrow the slots of the cards, whose states are the
    /// cards'.
    pub(super) fn state_slot(&self) -> Option<md3_design::app_style::StyleSlot> {
        let own = matches!(
            self.look,
            ExpansionLook::ListItem | ExpansionLook::Disclosure | ExpansionLook::Panel
        );
        (self.toggleable && own).then(|| self.look.slot())
    }

    /// What the theme sets for the state the header is in
    /// ([`StateMix::NONE`](crate::widget_kit::state_fade::StateMix::NONE)
    /// with no state patch).
    pub(super) fn state_mix(
        &self,
        theme: &ThemeManager,
        height: f32,
    ) -> crate::widget_kit::state_fade::StateMix {
        match self.state_slot() {
            Some(slot) => self.state.mix(
                theme,
                slot,
                &crate::widget_kit::style::StyleOverride::NONE,
                height,
                !self.interactive(),
            ),
            None => crate::widget_kit::state_fade::StateMix::NONE,
        }
    }

    pub(super) fn set_motion(&mut self, expanded: bool, chevron: f32) {
        if self.expanded != expanded || (self.chevron - chevron).abs() > f32::EPSILON {
            self.state.set_selected(expanded);
            self.expanded = expanded;
            self.chevron = chevron;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Space reserved on the right for the trailing chevron.
    pub(super) fn trailing_space(&self) -> f32 {
        if self.toggleable && self.look != ExpansionLook::Disclosure {
            INSET_DP + ICON_DP + 8.0
        } else {
            INSET_DP
        }
    }

    /// Left edge of the title.
    pub(super) fn title_x(&self, rect: LayoutRect) -> f32 {
        match self.look {
            ExpansionLook::Disclosure => rect.x + 12.0 + ICON_DP + 8.0,
            _ if self.leading.is_some() => rect.x + INSET_DP + ICON_DP + INSET_DP,
            _ => rect.x + INSET_DP,
        }
    }

    pub(super) fn chevron_rect(&self, rect: LayoutRect) -> LayoutRect {
        let y = rect.y + (rect.height - ICON_DP) * 0.5;
        match self.look {
            ExpansionLook::Disclosure => LayoutRect::new(rect.x + 12.0, y, ICON_DP, ICON_DP),
            _ => LayoutRect::new(
                rect.x + rect.width - INSET_DP - ICON_DP,
                y,
                ICON_DP,
                ICON_DP,
            ),
        }
    }

    pub(super) fn chevron_angle(&self) -> f32 {
        match self.look {
            // Right (collapsed) to down (expanded).
            ExpansionLook::Disclosure => (self.chevron - 1.0) * std::f32::consts::FRAC_PI_2,
            // Down (collapsed) to up (expanded).
            _ => self.chevron * std::f32::consts::PI,
        }
    }

    /// Width of the legend patch of a fieldset (text plus 4 dp each side).
    pub(super) fn legend_width(&self) -> f32 {
        let style = self.metrics.type_style(self.look.title_role());
        iron_engine_core::text::layout::TextLayout::shape_styled(&self.title, &style)
            .width
            .ceil()
            + 8.0
    }
}
