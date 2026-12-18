//! Browser side: `localStorage` and no file watchers.

use iron_engine_ui::declarative::Session;

/// The browser has no source files to watch.
pub fn watch_declarative(_session: &Session, _screen: &str, _theme: &str) {}
