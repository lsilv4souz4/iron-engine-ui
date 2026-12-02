//! # md3-fonts: embedded text fonts
//!
//! **Depends on:** no other workspace crate.
//!
//! Bytes of the variable families shipped with the engine, under the SIL Open Font
//! License 1.1 (`assets/*/OFL.txt`; origin and SHA-256 in `assets/*/provenance.json`):
//!
//! - **Geist Sans** (Vercel), `wght` axis 100–900 — feature `geist`;
//! - **Roboto** 3.015 (Google Fonts), `wdth` axis 75–100 and `wght` axis 100–900 —
//!   feature `roboto`.
//!
//! Without the matching feature the function returns `None` and nothing is embedded.

#![forbid(unsafe_code)]

/// An embedded text family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EmbeddedFamily {
    /// Geist Sans, variable `wght`.
    Geist,
    /// Roboto, variable `wdth` and `wght`.
    Roboto,
}

impl EmbeddedFamily {
    /// Family name stored in the font's `name` table.
    pub const fn family_name(self) -> &'static str {
        match self {
            Self::Geist => "Geist",
            Self::Roboto => "Roboto",
        }
    }
    /// Font file bytes, or `None` when the family's feature is off.
    pub fn bytes(self) -> Option<&'static [u8]> {
        match self {
            Self::Geist => geist(),
            Self::Roboto => roboto(),
        }
    }
}

/// `Geist-Variable.ttf` (feature `geist`).
pub fn geist() -> Option<&'static [u8]> {
    #[cfg(feature = "geist")]
    {
        Some(include_bytes!("../assets/geist/Geist-Variable.ttf"))
    }
    #[cfg(not(feature = "geist"))]
    {
        None
    }
}

/// `Roboto-Variable.ttf` (feature `roboto`).
pub fn roboto() -> Option<&'static [u8]> {
    #[cfg(feature = "roboto")]
    {
        Some(include_bytes!("../assets/roboto/Roboto-Variable.ttf"))
    }
    #[cfg(not(feature = "roboto"))]
    {
        None
    }
}
