//! # Web Storage and History Router APIs
//!
//! Typed state storage (localStorage / sessionStorage) and
//! history navigation with push_state/pop_state for the AdaptiveScaffold.

use std::collections::HashMap;

/// **In-memory only** key-value storage: it does not persist across
/// runs and has no quota or events. It is not localStorage.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WebStorage {
    data: HashMap<String, String>,
}

impl WebStorage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_item(&mut self, key: impl Into<String>, val: impl Into<String>) {
        self.data.insert(key.into(), val.into());
    }

    pub fn get_item(&self, key: &str) -> Option<&str> {
        self.data.get(key).map(|s| s.as_str())
    }

    pub fn remove_item(&mut self, key: &str) {
        self.data.remove(key);
    }

    pub fn clear(&mut self) {
        self.data.clear();
    }
}

/// Route navigation history in the History API style.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRouter {
    history: Vec<String>,
    current_index: usize,
}

impl Default for HistoryRouter {
    fn default() -> Self {
        Self {
            history: vec!["/".to_string()],
            current_index: 0,
        }
    }
}

impl HistoryRouter {
    pub fn new(initial_path: &str) -> Self {
        Self {
            history: vec![initial_path.to_string()],
            current_index: 0,
        }
    }

    pub fn current(&self) -> &str {
        self.history
            .get(self.current_index)
            .map(|s| s.as_str())
            .unwrap_or("/")
    }

    pub fn push_state(&mut self, path: &str) {
        self.history.truncate(self.current_index + 1);
        self.history.push(path.to_string());
        self.current_index = self.history.len() - 1;
    }

    pub fn replace_state(&mut self, path: &str) {
        if let Some(cur) = self.history.get_mut(self.current_index) {
            *cur = path.to_string();
        }
    }

    pub fn back(&mut self) -> bool {
        if self.current_index > 0 {
            self.current_index -= 1;
            true
        } else {
            false
        }
    }

    pub fn forward(&mut self) -> bool {
        if self.current_index + 1 < self.history.len() {
            self.current_index += 1;
            true
        } else {
            false
        }
    }
}
