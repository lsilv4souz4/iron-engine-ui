//! Layout restore errors (`RestoreLayoutError`).

use super::*;

/// A layout can only be restored when its panel instances are still owned here.
#[derive(Debug)]
pub enum RestoreLayoutError {
    /// The workspace model violated an invariant.
    InvalidModel(iron_engine_core::docking::InvariantError),
    /// The panel is not available in the registry.
    UnavailablePanel(iron_engine_core::docking::PanelId),
    /// The operation would remove an active panel.
    RemovesLivePanel(iron_engine_core::docking::PanelId),
    /// An interaction is in progress.
    InteractionInProgress,
    /// A panel factory failed.
    Factory(String),
}
impl RestoreLayoutError {
    /// Message in the requested language (`restore_*` keys of `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::Factory(e) => fill(strings.restore_factory_template, &[e.as_str()]),
            Self::RemovesLivePanel(id) => fill(
                strings.restore_removes_live_template,
                &[id.to_string().as_str()],
            ),
            Self::InteractionInProgress => strings.restore_interaction.to_string(),
            Self::InvalidModel(e) => fill(
                strings.restore_invalid_template,
                &[format!("{e:?}").as_str()],
            ),
            Self::UnavailablePanel(id) => fill(
                strings.restore_unavailable_template,
                &[id.to_string().as_str()],
            ),
        }
    }
}

impl std::fmt::Display for RestoreLayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}
impl std::error::Error for RestoreLayoutError {}
