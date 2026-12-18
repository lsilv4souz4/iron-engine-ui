//! Text input hints as `UITextInputTraits` values of the window's view.
//!
//! The view that takes the keys (winit's) answers the `UITextInputTraits`
//! getters from values it stores; this module turns the hints into those
//! values. UIKit reads them when the keyboard comes up, and again after
//! `reloadInputViews`.

use iron_platform::{TextAutofill, TextCapitalization, TextEnterKey, TextInputHints, TextKeyboard};

/// The values written to the view, as the raw `NSInteger`s of the UIKit
/// enums.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyboardTraits {
    /// `UIKeyboardType`.
    pub keyboard: isize,
    /// `UIReturnKeyType`.
    pub return_key: isize,
    /// `UITextAutocapitalizationType`.
    pub autocapitalization: isize,
    /// `UITextAutocorrectionType`.
    pub autocorrection: isize,
    /// `UITextSpellCheckingType`.
    pub spell_checking: isize,
    /// `secureTextEntry`.
    pub secure: bool,
    /// `UITextContentType` (its string), `None` for no autofill.
    pub content_type: Option<&'static str>,
}

/// `UITextAutocorrectionType` and `UITextSpellCheckingType`: the system's
/// choice.
const ASSIST_DEFAULT: isize = 0;
/// `UITextAutocorrectionType` and `UITextSpellCheckingType`: off.
const ASSIST_NO: isize = 1;

impl KeyboardTraits {
    /// What UIKit uses for a view that declares nothing: the default
    /// keyboard, sentences capitalized, correction as the user set it.
    pub(crate) const SYSTEM: Self = Self {
        keyboard: 0,
        return_key: 0,
        autocapitalization: 2,
        autocorrection: ASSIST_DEFAULT,
        spell_checking: ASSIST_DEFAULT,
        secure: false,
        content_type: None,
    };
}

/// `UIKeyboardType` of a keyboard. A password keeps the default layout: the
/// secure entry is what changes the keyboard.
fn keyboard_type(keyboard: TextKeyboard) -> isize {
    match keyboard {
        TextKeyboard::Text | TextKeyboard::Password => 0,
        TextKeyboard::Url => 3,
        TextKeyboard::Number => 4,
        TextKeyboard::Phone => 5,
        TextKeyboard::Email => 7,
        TextKeyboard::Decimal => 8,
        TextKeyboard::Search => 10,
    }
}

/// `UIReturnKeyType` of an Enter action. UIKit has no key for "previous" or
/// for a line break: both keep the default key.
fn return_key_type(enter: TextEnterKey) -> isize {
    match enter {
        TextEnterKey::Default | TextEnterKey::Previous | TextEnterKey::NewLine => 0,
        TextEnterKey::Go => 1,
        TextEnterKey::Next => 4,
        TextEnterKey::Search => 6,
        TextEnterKey::Send => 7,
        TextEnterKey::Done => 9,
    }
}

/// `UITextAutocapitalizationType` of a capitalization.
fn autocapitalization_type(capitalization: TextCapitalization) -> isize {
    match capitalization {
        TextCapitalization::None => 0,
        TextCapitalization::Words => 1,
        TextCapitalization::Sentences => 2,
        TextCapitalization::Characters => 3,
    }
}

/// The string of the `UITextContentType` of an autofill hint.
fn content_type(autofill: TextAutofill) -> &'static str {
    match autofill {
        TextAutofill::Username => "username",
        TextAutofill::Password => "password",
        TextAutofill::NewPassword => "new-password",
        TextAutofill::OneTimeCode => "one-time-code",
        TextAutofill::Email => "email",
        TextAutofill::Name => "name",
        TextAutofill::GivenName => "given-name",
        TextAutofill::FamilyName => "family-name",
        TextAutofill::Phone => "tel",
        TextAutofill::StreetAddress => "street-address",
        TextAutofill::City => "address-level2",
        TextAutofill::Region => "address-level1",
        TextAutofill::PostalCode => "postal-code",
        TextAutofill::Country => "country-name",
        TextAutofill::Organization => "organization",
        TextAutofill::CreditCardNumber => "cc-number",
        TextAutofill::CreditCardExpiry => "cc-exp",
        TextAutofill::CreditCardSecurityCode => "cc-csc",
        TextAutofill::CreditCardName => "cc-name",
        TextAutofill::Birthday => "bday",
        TextAutofill::Url => "url",
    }
}

/// The view's values for `hints`; `None` gives back what UIKit uses for a
/// view that declares nothing.
pub(crate) fn keyboard_traits(hints: Option<&TextInputHints>) -> KeyboardTraits {
    let Some(hints) = hints else {
        return KeyboardTraits::SYSTEM;
    };
    let assisted = hints.autocorrect && !hints.secret;
    let assist = if assisted { ASSIST_DEFAULT } else { ASSIST_NO };
    KeyboardTraits {
        keyboard: keyboard_type(hints.keyboard),
        return_key: return_key_type(hints.enter),
        autocapitalization: if hints.secret {
            0
        } else {
            autocapitalization_type(hints.capitalization)
        },
        autocorrection: assist,
        spell_checking: assist,
        secure: hints.secret,
        content_type: hints.autofill.map(content_type),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_hints_give_back_what_uikit_uses_by_itself() {
        let system = keyboard_traits(None);
        assert_eq!(system, KeyboardTraits::SYSTEM);
        assert_eq!(system.autocapitalization, 2, "sentences");
        assert_eq!(system.autocorrection, 0, "the user's setting");
        assert!(!system.secure);
        assert_eq!(system.content_type, None);
    }

    #[test]
    fn each_keyboard_has_its_uikit_type() {
        let of = |keyboard| {
            keyboard_traits(Some(&TextInputHints {
                keyboard,
                ..TextInputHints::default()
            }))
            .keyboard
        };
        assert_eq!(of(TextKeyboard::Text), 0);
        assert_eq!(of(TextKeyboard::Number), 4);
        assert_eq!(of(TextKeyboard::Decimal), 8);
        assert_eq!(of(TextKeyboard::Phone), 5);
        assert_eq!(of(TextKeyboard::Email), 7);
        assert_eq!(of(TextKeyboard::Url), 3);
        assert_eq!(of(TextKeyboard::Search), 10);
        assert_eq!(of(TextKeyboard::Password), 0);
    }

    #[test]
    fn enter_actions_map_to_return_keys_and_the_rest_stay_default() {
        let of = |enter| {
            keyboard_traits(Some(&TextInputHints {
                enter,
                ..TextInputHints::default()
            }))
            .return_key
        };
        assert_eq!(of(TextEnterKey::Default), 0);
        assert_eq!(of(TextEnterKey::Done), 9);
        assert_eq!(of(TextEnterKey::Go), 1);
        assert_eq!(of(TextEnterKey::Next), 4);
        assert_eq!(of(TextEnterKey::Search), 6);
        assert_eq!(of(TextEnterKey::Send), 7);
        assert_eq!(of(TextEnterKey::Previous), 0);
        assert_eq!(of(TextEnterKey::NewLine), 0);
    }

    #[test]
    fn a_secret_is_secure_and_never_assisted() {
        let secret = keyboard_traits(Some(&TextInputHints {
            keyboard: TextKeyboard::Password,
            secret: true,
            autocorrect: true,
            capitalization: TextCapitalization::Sentences,
            autofill: Some(TextAutofill::Password),
            ..TextInputHints::default()
        }));
        assert!(secret.secure);
        assert_eq!(secret.autocorrection, 1);
        assert_eq!(secret.spell_checking, 1);
        assert_eq!(secret.autocapitalization, 0);
        assert_eq!(secret.content_type, Some("password"));
    }

    #[test]
    fn plain_hints_turn_assistance_off_and_prose_leaves_it_to_the_user() {
        let plain = keyboard_traits(Some(&TextInputHints::default()));
        assert_eq!(plain.autocorrection, 1);
        assert_eq!(plain.autocapitalization, 0);
        let prose = keyboard_traits(Some(&TextInputHints {
            autocorrect: true,
            capitalization: TextCapitalization::Sentences,
            ..TextInputHints::default()
        }));
        assert_eq!(prose.autocorrection, 0);
        assert_eq!(prose.spell_checking, 0);
        assert_eq!(prose.autocapitalization, 2);
    }

    #[test]
    fn every_autofill_hint_has_a_distinct_content_type() {
        let mut seen = std::collections::BTreeSet::new();
        for hint in TextAutofill::ALL {
            let name = content_type(hint);
            assert!(!name.is_empty());
            assert!(seen.insert(name), "{name} twice");
        }
        assert_eq!(content_type(TextAutofill::OneTimeCode), "one-time-code");
        assert_eq!(content_type(TextAutofill::NewPassword), "new-password");
    }
}
