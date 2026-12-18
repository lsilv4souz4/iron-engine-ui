//! # Text input traits shared by every text widget
//!
//! A text widget derives its
//! [`TextInputTraits`](iron_engine_core::core::text_input::TextInputTraits)
//! from what it already knows (a password is secret, an e-mail field wants
//! the e-mail keyboard, a text area takes prose), so an app gets the right
//! on-screen keyboard without asking. What the app does ask for is kept in a
//! [`TextInputOverrides`] and laid over the derived value:
//!
//! ```ignore
//! fn text_input_traits(&self) -> Option<TextInputTraits> {
//!     // Same gate as `ime_caret_area`: only while it edits text.
//!     if self.disabled || self.readonly || !self.focused {
//!         return None;
//!     }
//!     Some(self.input_traits.apply(TextInputTraits::prose()))
//! }
//! ```
//!
//! The builders come from
//! [`text_input_builders!`](crate::text_input_builders), so every text widget
//! has the same names, docs and signatures.
//!
//! Whether the content is secret is never an override: it follows the widget
//! (a password or sensitive field), so no builder can expose a secret to the
//! keyboard's suggestions.

use iron_engine_core::core::text_input::{
    AutofillHint, Capitalization, EnterAction, KeyboardKind, TextInputTraits,
};

/// What the app set over the traits a text widget derives. Empty (`NONE`)
/// until a builder sets something; plain `Copy` data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextInputOverrides {
    keyboard: Option<KeyboardKind>,
    autofill: Option<AutofillHint>,
    enter: Option<EnterAction>,
    capitalization: Option<Capitalization>,
    autocorrect: Option<bool>,
}

impl TextInputOverrides {
    /// Nothing set: the widget's derived traits are reported as they are.
    pub const NONE: Self = Self {
        keyboard: None,
        autofill: None,
        enter: None,
        capitalization: None,
        autocorrect: None,
    };

    /// Nothing was set.
    pub const fn is_empty(&self) -> bool {
        self.keyboard.is_none()
            && self.autofill.is_none()
            && self.enter.is_none()
            && self.capitalization.is_none()
            && self.autocorrect.is_none()
    }

    /// The on-screen keyboard asked for.
    pub const fn keyboard(&self) -> Option<KeyboardKind> {
        self.keyboard
    }

    /// The autofill hint asked for.
    pub const fn autofill(&self) -> Option<AutofillHint> {
        self.autofill
    }

    /// The Enter action asked for.
    pub const fn enter_action(&self) -> Option<EnterAction> {
        self.enter
    }

    /// The capitalization asked for.
    pub const fn capitalization(&self) -> Option<Capitalization> {
        self.capitalization
    }

    /// The correction asked for.
    pub const fn autocorrect(&self) -> Option<bool> {
        self.autocorrect
    }

    /// Asks for `keyboard`, whatever the widget derives.
    pub fn set_keyboard(&mut self, keyboard: KeyboardKind) {
        self.keyboard = Some(keyboard);
    }

    /// Asks for the autofill `hint`, whatever the widget derives.
    pub fn set_autofill(&mut self, hint: AutofillHint) {
        self.autofill = Some(hint);
    }

    /// Asks for the Enter action `enter`, whatever the widget derives.
    pub fn set_enter_action(&mut self, enter: EnterAction) {
        self.enter = Some(enter);
    }

    /// Asks for `capitalization`, whatever the widget derives.
    pub fn set_capitalization(&mut self, capitalization: Capitalization) {
        self.capitalization = Some(capitalization);
    }

    /// Turns the keyboard's correction on or off, whatever the widget
    /// derives.
    pub fn set_autocorrect(&mut self, autocorrect: bool) {
        self.autocorrect = Some(autocorrect);
    }

    /// `derived` with what was set laid over it. `multiline` and `secret`
    /// are the widget's own and pass through unchanged.
    pub const fn apply(&self, derived: TextInputTraits) -> TextInputTraits {
        TextInputTraits {
            keyboard: match self.keyboard {
                Some(keyboard) => keyboard,
                None => derived.keyboard,
            },
            autofill: match self.autofill {
                Some(hint) => Some(hint),
                None => derived.autofill,
            },
            enter: match self.enter {
                Some(enter) => enter,
                None => derived.enter,
            },
            capitalization: match self.capitalization {
                Some(capitalization) => capitalization,
                None => derived.capitalization,
            },
            autocorrect: match self.autocorrect {
                Some(autocorrect) => autocorrect,
                None => derived.autocorrect,
            },
            multiline: derived.multiline,
            secret: derived.secret,
        }
    }
}

/// The keyboard for a number typed with `decimals` decimal places.
pub const fn number_keyboard(decimals: u32) -> KeyboardKind {
    if decimals == 0 {
        KeyboardKind::Number
    } else {
        KeyboardKind::Decimal
    }
}

/// The text-input builders, identical in every text widget: `with_keyboard`,
/// `with_autofill`, `with_enter_action`, `with_capitalization`,
/// `with_autocorrect`, plus `text_input_overrides` and
/// `set_text_input_overrides`.
///
/// Forms, inside an `impl` block:
///
/// - `field input_traits`: the widget keeps a
///   [`TextInputOverrides`](crate::widget_kit::text_input::TextInputOverrides)
///   in the named field (any field path);
/// - `delegate |this| expr`: the overrides live in an inner widget that has
///   these same methods (`delegate |this| this.field`). When reading and
///   writing take different expressions, give both (`delegate |this|
///   this.host.anchor(), mut this.host.anchor_mut()`);
/// - `get |this| expr, set |this, value| expr`: any other place, read and
///   written by the two expressions.
///
/// ```ignore
/// impl Md3Foo {
///     text_input_builders!(field input_traits);
/// }
/// ```
#[macro_export]
macro_rules! text_input_builders {
    (field $($field:ident).+) => {
        $crate::text_input_builders!(
            @api [|this| this.$($field).+]
            [|this, value| this.$($field).+ = value]
        );
    };
    (delegate |$t:ident| $inner:expr) => {
        $crate::text_input_builders!(delegate |$t| $inner, mut $inner);
    };
    (delegate |$t:ident| $inner:expr, mut $inner_mut:expr) => {
        $crate::text_input_builders!(
            @api [|$t| $inner.text_input_overrides()]
            [|$t, value| $inner_mut.set_text_input_overrides(value)]
        );
    };
    (get |$g:ident| $get:expr, set |$s:ident, $sv:ident| $set:expr) => {
        $crate::text_input_builders!(@api [|$g| $get] [|$s, $sv| $set]);
    };
    (@api [|$g:ident| $get:expr] [|$s:ident, $sv:ident| $set:expr]) => {
        /// What the app set over the text-input traits this widget derives
        /// (see [`with_keyboard`](Self::with_keyboard)).
        pub fn text_input_overrides(
            &self,
        ) -> $crate::widget_kit::text_input::TextInputOverrides {
            let $g = self;
            $get
        }

        /// Replaces what the app set over the derived text-input traits.
        /// The host reads the traits again on its next frame.
        pub fn set_text_input_overrides(
            &mut self,
            overrides: $crate::widget_kit::text_input::TextInputOverrides,
        ) {
            let $s = self;
            let $sv = overrides;
            $set;
        }

        /// The on-screen keyboard shown while this widget edits text
        /// (e-mail, number, phone...). Replaces the one the widget derives
        /// from its own configuration; a physical keyboard is not
        /// restricted by it.
        #[must_use]
        pub fn with_keyboard(
            mut self,
            keyboard: ::iron_engine_core::core::text_input::KeyboardKind,
        ) -> Self {
            let mut overrides = self.text_input_overrides();
            overrides.set_keyboard(keyboard);
            self.set_text_input_overrides(overrides);
            self
        }

        /// What the system may offer to fill in (saved credentials, the
        /// user's contact card, a code received by message).
        #[must_use]
        pub fn with_autofill(
            mut self,
            hint: ::iron_engine_core::core::text_input::AutofillHint,
        ) -> Self {
            let mut overrides = self.text_input_overrides();
            overrides.set_autofill(hint);
            self.set_text_input_overrides(overrides);
            self
        }

        /// What the Enter key of the on-screen keyboard does, which decides
        /// its label or icon (done, next, search, send...). The key still
        /// reaches the widget as Enter.
        #[must_use]
        pub fn with_enter_action(
            mut self,
            enter: ::iron_engine_core::core::text_input::EnterAction,
        ) -> Self {
            let mut overrides = self.text_input_overrides();
            overrides.set_enter_action(enter);
            self.set_text_input_overrides(overrides);
            self
        }

        /// Which letters the on-screen keyboard starts in upper case
        /// (words for a name, sentences for prose, characters for a code).
        #[must_use]
        pub fn with_capitalization(
            mut self,
            capitalization: ::iron_engine_core::core::text_input::Capitalization,
        ) -> Self {
            let mut overrides = self.text_input_overrides();
            overrides.set_capitalization(capitalization);
            self.set_text_input_overrides(overrides);
            self
        }

        /// Lets the on-screen keyboard correct and suggest words, or not.
        /// A secret field is never corrected, whatever is asked here.
        #[must_use]
        pub fn with_autocorrect(mut self, autocorrect: bool) -> Self {
            let mut overrides = self.text_input_overrides();
            overrides.set_autocorrect(autocorrect);
            self.set_text_input_overrides(overrides);
            self
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_set_reports_the_derived_traits() {
        let derived = TextInputTraits::prose();
        assert!(TextInputOverrides::NONE.is_empty());
        assert_eq!(TextInputOverrides::default(), TextInputOverrides::NONE);
        assert_eq!(TextInputOverrides::NONE.apply(derived), derived);
    }

    #[test]
    fn each_override_replaces_one_field() {
        let mut overrides = TextInputOverrides::NONE;
        overrides.set_keyboard(KeyboardKind::Phone);
        overrides.set_autofill(AutofillHint::Phone);
        overrides.set_enter_action(EnterAction::Next);
        overrides.set_capitalization(Capitalization::Words);
        overrides.set_autocorrect(true);
        assert!(!overrides.is_empty());
        assert_eq!(
            overrides.apply(TextInputTraits::new()),
            TextInputTraits::new()
                .with_keyboard(KeyboardKind::Phone)
                .with_autofill(AutofillHint::Phone)
                .with_enter(EnterAction::Next)
                .with_capitalization(Capitalization::Words)
                .with_autocorrect(true)
        );
    }

    #[test]
    fn a_secret_stays_secret_under_any_override() {
        let mut overrides = TextInputOverrides::NONE;
        overrides.set_keyboard(KeyboardKind::Number);
        overrides.set_autocorrect(true);
        let pin = overrides.apply(TextInputTraits::password());
        assert_eq!(pin.keyboard, KeyboardKind::Number);
        assert!(pin.is_secret());
        assert!(!pin.allows_autocorrect());
        assert!(overrides.apply(TextInputTraits::prose()).multiline);
    }

    #[test]
    fn whole_numbers_take_the_number_keyboard() {
        assert_eq!(number_keyboard(0), KeyboardKind::Number);
        assert_eq!(number_keyboard(2), KeyboardKind::Decimal);
    }
}
