//! # Settings page
//!
//! [`Md3SettingsPage`] builds a settings screen from a declarative
//! [`SettingsSchema`]: sections of items (toggle, choice, slider, text, link
//! to a subpage, custom widget), each bound to a signal of the app, with
//! search across every section and subpage and "restore default".
//!
//! The schema maps to existing controls (`Md3Switch`, `Md3Select`,
//! `Md3Slider`, `Md3TextField`, `Md3List` rows) mounted once; values,
//! search and navigation only change signals and the visibility of mounted
//! rows, so the page is never rebuilt.

mod page;
mod schema;
mod slot;
#[cfg(test)]
mod tests;

pub use page::Md3SettingsPage;
pub use schema::{
    CustomSettingBuilder, SettingItem, SettingKind, SettingValue, SettingsSchema, SettingsSection,
};
