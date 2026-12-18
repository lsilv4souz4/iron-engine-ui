//! Command registration errors (`CommandError`).

use super::*;

/// Why a registration was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandError {
    /// Another command already has this id.
    DuplicateId(String),
    /// The shortcut is taken by the command `existing`.
    ShortcutConflict {
        /// Conflicting shortcut.
        chord: KeyChord,
        /// Command that already uses the shortcut.
        existing: String,
    },
}

impl CommandError {
    /// Message in the requested language (`command_*` keys of `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::DuplicateId(id) => fill(strings.command_duplicate_template, &[id.as_str()]),
            Self::ShortcutConflict { chord, existing } => fill(
                strings.command_conflict_template,
                &[chord.to_string().as_str(), existing.as_str()],
            ),
        }
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for CommandError {}
