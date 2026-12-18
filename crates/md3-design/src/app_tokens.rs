//! Tokens an application registers in the theme under its own names.
//!
//! The scheme has a fixed set of roles; an application usually has a few
//! values of its own on top (a brand accent, a success color, the width of a
//! side panel). Registered in the theme, they change with it: a
//! `ThemeScope` can swap them for a subtree, and a color that references a
//! role follows dark mode and the seed.
//!
//! ```
//! use md3_design::color::Argb;
//! use md3_design::{ColorRole, DesignConfig, ThemeManager, TokenValue};
//!
//! let theme = ThemeManager::from_config(
//!     DesignConfig::default()
//!         .with_token("brand", Argb::from_rgb(0x00, 0x5A, 0xC1))
//!         .with_token("accent", ColorRole::Tertiary)
//!         .with_token("panel-width", 320.0),
//! )?;
//! assert_eq!(theme.token_color("brand"), Some(Argb::from_rgb(0x00, 0x5A, 0xC1)));
//! assert_eq!(theme.token_color("accent"), Some(theme.scheme().tertiary));
//! assert_eq!(theme.token_number("panel-width"), Some(320.0));
//! assert_eq!(theme.token("missing"), None::<TokenValue>);
//! # Ok::<(), md3_design::UiMetricsError>(())
//! ```

use std::sync::Arc;

use crate::app_style::{FillRole, StateColor};
use crate::color::{Argb, DynamicScheme};
use crate::color_role::ColorRole;

/// The value of an application token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TokenValue {
    /// A fixed color, the same in light and dark.
    Color(Argb),
    /// A role of the scheme: the color follows dark mode, the seed, the
    /// contrast level and the colors the application pinned.
    Role(ColorRole),
    /// A number (a size in dp, an opacity, a count: the application decides).
    Number(f32),
}

impl TokenValue {
    /// The color of the token in `scheme`; `None` for a number.
    pub fn color(self, scheme: &DynamicScheme) -> Option<Argb> {
        match self {
            Self::Color(color) => Some(color),
            Self::Role(role) => Some(role.color(scheme)),
            Self::Number(_) => None,
        }
    }

    /// The number of the token; `None` for a color.
    pub fn number(self) -> Option<f32> {
        match self {
            Self::Number(number) => Some(number),
            Self::Color(_) | Self::Role(_) => None,
        }
    }

    /// The token as a state color (content, state layer): a role stays a
    /// role, so it keeps following the theme. `None` for a number.
    pub fn state_color(self) -> Option<StateColor> {
        match self {
            Self::Color(color) => Some(StateColor::Custom(color)),
            Self::Role(role) => Some(StateColor::Role(role)),
            Self::Number(_) => None,
        }
    }

    /// The token as a fill of the app style, resolved in `scheme`. `None` for
    /// a number. A fill holds an explicit color, so a token that references
    /// a role is resolved now: read it again when the theme changes.
    pub fn fill(self, scheme: &DynamicScheme) -> Option<FillRole> {
        self.color(scheme).map(FillRole::Custom)
    }
}

impl From<Argb> for TokenValue {
    fn from(color: Argb) -> Self {
        Self::Color(color)
    }
}

impl From<ColorRole> for TokenValue {
    fn from(role: ColorRole) -> Self {
        Self::Role(role)
    }
}

impl From<f32> for TokenValue {
    fn from(number: f32) -> Self {
        Self::Number(number)
    }
}

/// The application tokens of a theme: a small table of named values.
///
/// Names are `&'static str` and compared by content. The table is shared
/// when cloned and allocates only once a token is registered; lookups scan
/// it, which is the fastest choice for the handful of tokens an application
/// has. Use lowercase names with hyphens: each token is exported as the CSS
/// variable `--app-<name>`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppTokens(Option<Arc<Vec<(&'static str, TokenValue)>>>);

impl AppTokens {
    /// No token.
    pub const NONE: Self = Self(None);

    /// An empty table (same as `Default`).
    pub fn new() -> Self {
        Self::NONE
    }

    /// Same table with `name` set to `value`.
    #[must_use]
    pub fn with(mut self, name: &'static str, value: impl Into<TokenValue>) -> Self {
        self.set(name, Some(value.into()));
        self
    }

    /// Sets `name` to a value, or removes it with `None`. `true` when the
    /// table changed. A number that is not finite is not stored.
    pub fn set(&mut self, name: &'static str, value: Option<TokenValue>) -> bool {
        let value = value.filter(|v| !matches!(v, TokenValue::Number(n) if !n.is_finite()));
        if self.get(name) == value {
            return false;
        }
        let entries = Arc::make_mut(self.0.get_or_insert_with(Default::default));
        let at = entries.iter().position(|(n, _)| *n == name);
        match (at, value) {
            (Some(at), Some(value)) => {
                if let Some(entry) = entries.get_mut(at) {
                    entry.1 = value;
                }
            }
            (Some(at), None) => {
                entries.remove(at);
            }
            (None, Some(value)) => entries.push((name, value)),
            (None, None) => {}
        }
        if entries.is_empty() {
            self.0 = None;
        }
        true
    }

    /// The value registered as `name`.
    pub fn get(&self, name: &str) -> Option<TokenValue> {
        self.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// The color of the token `name` in `scheme`.
    pub fn color(&self, name: &str, scheme: &DynamicScheme) -> Option<Argb> {
        self.get(name).and_then(|value| value.color(scheme))
    }

    /// The number of the token `name`.
    pub fn number(&self, name: &str) -> Option<f32> {
        self.get(name).and_then(TokenValue::number)
    }

    /// `true` when no token is registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many tokens are registered.
    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |entries| entries.len())
    }

    /// The tokens, in the order they were registered.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, TokenValue)> + '_ {
        self.0.iter().flat_map(|entries| entries.iter().copied())
    }

    /// This table with the tokens of `over` on top: a name in both takes the
    /// value of `over`.
    #[must_use]
    pub fn merged(mut self, over: &Self) -> Self {
        for (name, value) in over.iter() {
            self.set(name, Some(value));
        }
        self
    }
}
