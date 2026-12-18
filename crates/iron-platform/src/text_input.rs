//! Text input hints: what the focused text field tells the system keyboard.
//!
//! The host hands a [`TextInputHints`] to
//! [`NativeWindowQueries::set_text_input_hints`](crate::NativeWindowQueries::set_text_input_hints)
//! when the focused text field (or what it expects) changes. A platform
//! whose keyboard can be configured from native code maps the hints to its
//! own vocabulary (`UITextInputTraits` on iOS); the others answer
//! [`PlatformError::Unsupported`](crate::PlatformError::Unsupported).
//!
//! Plain data in the interface's terms; no platform names here.

/// Which on-screen keyboard fits the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextKeyboard {
    /// Any text (the default).
    #[default]
    Text,
    /// Whole numbers.
    Number,
    /// Numbers with a decimal separator.
    Decimal,
    /// A phone number.
    Phone,
    /// An e-mail address.
    Email,
    /// A web address.
    Url,
    /// A search term.
    Search,
    /// A password.
    Password,
}

impl TextKeyboard {
    /// Every keyboard, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::Text,
        Self::Number,
        Self::Decimal,
        Self::Phone,
        Self::Email,
        Self::Url,
        Self::Search,
        Self::Password,
    ];
}

/// What the field holds, so the system can offer to fill it in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextAutofill {
    /// Account name or login.
    Username,
    /// The current password of an account.
    Password,
    /// A password being created.
    NewPassword,
    /// A one-time code.
    OneTimeCode,
    /// E-mail address.
    Email,
    /// Full name.
    Name,
    /// Given (first) name.
    GivenName,
    /// Family (last) name.
    FamilyName,
    /// Phone number.
    Phone,
    /// Full street address.
    StreetAddress,
    /// City or locality.
    City,
    /// State, province or region.
    Region,
    /// Postal code.
    PostalCode,
    /// Country.
    Country,
    /// Company or organization.
    Organization,
    /// Payment card number.
    CreditCardNumber,
    /// Payment card expiry date.
    CreditCardExpiry,
    /// Payment card security code.
    CreditCardSecurityCode,
    /// Name written on the payment card.
    CreditCardName,
    /// Date of birth.
    Birthday,
    /// Web address.
    Url,
}

impl TextAutofill {
    /// Every hint, in declaration order.
    pub const ALL: [Self; 21] = [
        Self::Username,
        Self::Password,
        Self::NewPassword,
        Self::OneTimeCode,
        Self::Email,
        Self::Name,
        Self::GivenName,
        Self::FamilyName,
        Self::Phone,
        Self::StreetAddress,
        Self::City,
        Self::Region,
        Self::PostalCode,
        Self::Country,
        Self::Organization,
        Self::CreditCardNumber,
        Self::CreditCardExpiry,
        Self::CreditCardSecurityCode,
        Self::CreditCardName,
        Self::Birthday,
        Self::Url,
    ];
}

/// What the Enter key of the on-screen keyboard does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextEnterKey {
    /// The platform's choice (the default).
    #[default]
    Default,
    /// Finishes the input.
    Done,
    /// Goes to what was typed.
    Go,
    /// Moves to the next field.
    Next,
    /// Moves to the previous field.
    Previous,
    /// Runs a search.
    Search,
    /// Sends a message.
    Send,
    /// Inserts a line break.
    NewLine,
}

impl TextEnterKey {
    /// Every action, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::Default,
        Self::Done,
        Self::Go,
        Self::Next,
        Self::Previous,
        Self::Search,
        Self::Send,
        Self::NewLine,
    ];
}

/// Which letters the on-screen keyboard starts in upper case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextCapitalization {
    /// None (the default).
    #[default]
    None,
    /// The first letter of each word.
    Words,
    /// The first letter of each sentence.
    Sentences,
    /// Every letter.
    Characters,
}

impl TextCapitalization {
    /// Every mode, in declaration order.
    pub const ALL: [Self; 4] = [Self::None, Self::Words, Self::Sentences, Self::Characters];
}

/// What the focused text field expects of the system keyboard. The default
/// is plain text with nothing assisted, which is also what a platform goes
/// back to when no text field has the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextInputHints {
    /// On-screen keyboard that fits the field.
    pub keyboard: TextKeyboard,
    /// What the system may offer to fill in; `None` asks for no autofill.
    pub autofill: Option<TextAutofill>,
    /// What the Enter key does, already resolved for the field (a
    /// multi-line field says [`TextEnterKey::NewLine`]).
    pub enter: TextEnterKey,
    /// Letters the keyboard starts in upper case.
    pub capitalization: TextCapitalization,
    /// The keyboard may correct and suggest words. The host never sets it
    /// for a secret field.
    pub autocorrect: bool,
    /// The content is hidden: no suggestions, no learning.
    pub secret: bool,
}
