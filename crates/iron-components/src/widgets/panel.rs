//! # Panel, fieldset and expansion panel
//!
//! Three containers on top of the accordion expansion engine
//! (`accordion.rs`): the same height and chevron spring, the same clipping of the
//! collapsed content (out of layout and semantics), the same focusable header with
//! `expanded` and `controls`, the same rest state (`tick() == false`). Only the
//! appearance and semantics of each change:
//!
//! - [`Md3Panel`]: `surface_container` surface with a title bar (Title
//!   Medium), actions on the right and an optional toggle. Group named by the title;
//!   without a toggle, the title is a heading (level 3).
//! - [`Md3Fieldset`]: `outline_variant` outline with the legend over the top
//!   border. Group named by the legend; optional toggle.
//! - [`Md3ExpansionPanel`]: elevated card (level 1) that expands, with optional
//!   supporting text. Always toggles; closed by default.

use std::rc::Rc;

use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::widget::Widget;

use super::accordion::{delegate_section, section_methods, ExpansionLook, ExpansionSection};

/// Panel with a title bar, actions and an optional toggle. Open by default.
///
/// ```
/// use iron_components::widgets::{ButtonVariant, Md3Button, Md3Panel, Md3Text};
///
/// let panel = Md3Panel::new("Resumo", Md3Text::new("3 itens"))
///     .with_action(Md3Button::new("Editar", ButtonVariant::Text))
///     .with_toggle(true);
/// assert!(panel.is_expanded());
/// ```
#[derive(Debug)]
pub struct Md3Panel {
    section: ExpansionSection,
}

impl Md3Panel {
    /// Creates a panel with a title and child content.
    pub fn new(title: impl Into<String>, child: impl Widget + 'static) -> Self {
        Self {
            section: ExpansionSection::new(ExpansionLook::Panel, title.into(), Box::new(child))
                .with_toggleable(false),
        }
    }

    /// Adds an action widget (button, icon button) to the right of the title.
    pub fn with_action(mut self, action: impl Widget + 'static) -> Self {
        self.section = self.section.with_actions(vec![Box::new(action)]);
        self
    }

    /// Shows the chevron and lets the header collapse the body.
    pub fn with_toggle(mut self, toggle: bool) -> Self {
        let open = self.section.is_expanded();
        self.section = self.section.with_toggleable(toggle);
        if toggle {
            self.section = self.section.with_expanded_prop(Prop::from(open));
        }
        self
    }

    /// Open state (only meaningful with [`with_toggle`](Self::with_toggle)).
    pub fn with_expanded(mut self, expanded: impl Into<Prop<bool>>) -> Self {
        self.section = self.section.with_expanded_prop(expanded.into());
        self
    }

    /// Called with the new state after every user toggle.
    pub fn with_on_toggle(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.section = self.section.with_on_toggle(Rc::new(callback));
        self
    }

    /// Disables (or enables) the panel.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.section = self.section.with_disabled(disabled);
        self
    }

    section_methods!();
}

delegate_section!(Md3Panel);

/// Fieldset: outline with the legend on the top border; group named by the
/// legend. Optional toggle (open by default).
///
/// ```
/// use iron_components::widgets::{Md3Fieldset, Md3Text};
///
/// let address = Md3Fieldset::new("Address", Md3Text::new("10 A Street")).with_toggle(true);
/// assert!(address.is_expanded());
/// ```
#[derive(Debug)]
pub struct Md3Fieldset {
    section: ExpansionSection,
}

impl Md3Fieldset {
    /// Creates a fieldset with a legend and child content.
    pub fn new(legend: impl Into<String>, child: impl Widget + 'static) -> Self {
        Self {
            section: ExpansionSection::new(ExpansionLook::Fieldset, legend.into(), Box::new(child))
                .with_toggleable(false),
        }
    }

    /// Shows a chevron after the legend and lets it collapse the body.
    pub fn with_toggle(mut self, toggle: bool) -> Self {
        let open = self.section.is_expanded();
        self.section = self.section.with_toggleable(toggle);
        if toggle {
            self.section = self.section.with_expanded_prop(Prop::from(open));
        }
        self
    }

    /// Open state (only meaningful with [`with_toggle`](Self::with_toggle)).
    pub fn with_expanded(mut self, expanded: impl Into<Prop<bool>>) -> Self {
        self.section = self.section.with_expanded_prop(expanded.into());
        self
    }

    /// Called with the new state after every user toggle.
    pub fn with_on_toggle(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.section = self.section.with_on_toggle(Rc::new(callback));
        self
    }

    /// Disables (or enables) the fieldset.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.section = self.section.with_disabled(disabled);
        self
    }

    section_methods!();
}

delegate_section!(Md3Fieldset);

/// Expansion panel: elevated card whose header (title and optional supporting
/// text) opens and closes the content. Closed by default.
///
/// ```
/// use iron_components::widgets::{Md3ExpansionPanel, Md3Text};
///
/// let panel = Md3ExpansionPanel::new("Delivery", Md3Text::new("Express"))
///     .with_supporting_text("Arrives tomorrow");
/// assert!(!panel.is_expanded());
/// ```
#[derive(Debug)]
pub struct Md3ExpansionPanel {
    section: ExpansionSection,
}

impl Md3ExpansionPanel {
    /// Creates an expandable panel (card variant) with a title and child content.
    pub fn new(title: impl Into<String>, child: impl Widget + 'static) -> Self {
        Self {
            section: ExpansionSection::new(ExpansionLook::Card, title.into(), Box::new(child)),
        }
    }

    /// Second line of the header (Body Medium).
    pub fn with_supporting_text(mut self, text: impl Into<String>) -> Self {
        self.section = self.section.with_supporting(Some(text.into()));
        self
    }

    /// Leading Material Symbol by name.
    pub fn with_leading_icon(mut self, name: &str) -> Self {
        self.section = self.section.with_leading_icon(Some(name));
        self
    }

    /// Open state: a value or a signal (a writable signal receives the user).
    pub fn with_expanded(mut self, expanded: impl Into<Prop<bool>>) -> Self {
        self.section = self.section.with_expanded_prop(expanded.into());
        self
    }

    /// Called with the new state after every user toggle.
    pub fn with_on_toggle(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.section = self.section.with_on_toggle(Rc::new(callback));
        self
    }

    /// Disables (or enables) the expansion panel.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.section = self.section.with_disabled(disabled);
        self
    }

    section_methods!();
}

delegate_section!(Md3ExpansionPanel);
