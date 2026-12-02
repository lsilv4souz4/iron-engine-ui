//! APG disclosure (`Md3Disclosure`).

use super::*;

// --------------------------------------------------------------- disclosure

/// APG disclosure: a button (leading chevron and label) that shows or hides
/// its content. Collapsed by default.
///
/// ```
/// use iron_controls::accordion::Md3Disclosure;
/// use iron_controls::text::Md3Text;
///
/// let details = Md3Disclosure::new("Details", Md3Text::new("Content"))
///     .with_expanded(true)
///     .with_on_toggle(|open| println!("open: {open}"));
/// assert!(details.is_expanded());
/// ```
#[derive(Debug)]
pub struct Md3Disclosure {
    pub(super) section: ExpansionSection,
}

impl Md3Disclosure {
    /// Creates the item with a title and content.
    pub fn new(title: impl Into<String>, child: impl Widget + 'static) -> Self {
        Self {
            section: ExpansionSection::new(
                ExpansionLook::Disclosure,
                title.into(),
                Box::new(child),
            ),
        }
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

    /// Sets whether the item is disabled.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.section = self.section.with_disabled(disabled);
        self
    }

    section_methods!();
}

delegate_section!(Md3Disclosure);
