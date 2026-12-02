//! `--dev-state=<file>` (or the `IRON_DEV_STATE` variable). A tiny
//! `key=value` text, one pair per line, that the live-preview runner `iron-dev`
//! uses to restart the gallery on the same page and theme after a rebuild:
//!
//! ```text
//! page=theme-editor
//! dark=true
//! preset=ocean
//! ```
//!
//! At startup the file is read when it exists. While the gallery runs, it is
//! rewritten whenever the page or the theme changes. Unknown keys and invalid
//! values are ignored. Native only: the browser build never touches files.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// Page and theme saved in the state file. `None` keeps the default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DevState {
    /// Catalog page id, or `home`.
    pub page: Option<String>,
    /// Dark mode.
    pub dark: Option<bool>,
    /// Theme preset id (`ThemePreset::find`), or `default` for the default theme.
    pub preset: Option<String>,
}

impl DevState {
    /// Parses the `key=value` lines of a state file.
    pub fn parse(text: &str) -> Self {
        let mut state = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match key.trim() {
                "page" => state.page = Some(value.to_owned()),
                "dark" => state.dark = value.parse().ok(),
                "preset" => state.preset = Some(value.to_owned()),
                _ => {}
            }
        }
        state
    }

    /// The state as file text (fields that are not set are left out).
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        if let Some(page) = &self.page {
            out.push_str(&format!("page={page}\n"));
        }
        if let Some(dark) = self.dark {
            out.push_str(&format!("dark={dark}\n"));
        }
        if let Some(preset) = &self.preset {
            out.push_str(&format!("preset={preset}\n"));
        }
        out
    }

    /// Reads `path`; `None` when the file does not exist or cannot be read.
    pub fn load(path: &Path) -> Option<Self> {
        std::fs::read_to_string(path)
            .ok()
            .map(|text| Self::parse(&text))
    }
}

/// The state file of a running gallery. Writes only when the text changes.
#[derive(Debug)]
pub struct DevStateFile {
    path: PathBuf,
    last: RefCell<String>,
}

impl DevStateFile {
    /// A file that will be written at `path`.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            last: RefCell::new(String::new()),
        }
    }

    /// Rewrites the file when `state` differs from the last text written.
    /// Write errors are ignored: the file is a development aid, not data.
    pub fn save(&self, state: &DevState) {
        let text = state.to_text();
        if *self.last.borrow() == text {
            return;
        }
        if std::fs::write(&self.path, &text).is_ok() {
            *self.last.borrow_mut() = text;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_known_keys_and_ignores_the_rest() {
        let state = DevState::parse("page=theme-editor\ndark=true\npreset=ocean\nscroll=12\nx\n");
        assert_eq!(state.page.as_deref(), Some("theme-editor"));
        assert_eq!(state.dark, Some(true));
        assert_eq!(state.preset.as_deref(), Some("ocean"));
        let bad = DevState::parse("dark=maybe\npage=\n");
        assert_eq!(bad, DevState::default());
    }

    #[test]
    fn to_text_round_trips_through_parse() {
        let state = DevState {
            page: Some("inputs".into()),
            dark: Some(false),
            preset: Some("default".into()),
        };
        assert_eq!(DevState::parse(&state.to_text()), state);
        assert_eq!(DevState::default().to_text(), "");
    }
}
