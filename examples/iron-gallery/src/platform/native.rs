//! Desktop side: files on disk and file watchers.

use iron_engine_ui::declarative::{watch, watch_theme, HotReload, Session};
use iron_engine_ui::docking::{DockPersistenceController, FileWorkspaceStorage};
use std::cell::RefCell;

thread_local! {
    /// Reload watchers (screen and theme) of the declarative page; each one
    /// stops when dropped, so they live here with the session.
    static WATCHERS: RefCell<Vec<HotReload>> = const { RefCell::new(Vec::new()) };
}

/// Docking layout saved in the user-data directory of `app`.
pub fn dock_persistence(app: &str, file: &str) -> Result<DockPersistenceController, String> {
    FileWorkspaceStorage::for_app(app, file)
        .map(DockPersistenceController::new)
        .map_err(|e| e.to_string())
}

/// Debug builds reload `screen` and `theme` on save (in release `watch` does
/// nothing). Only the latest page instance is watched: dropping the old
/// handles stops their threads.
pub fn watch_declarative(session: &Session, screen: &str, theme: &str) {
    WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.clear();
        w.extend(watch(session, screen));
        w.extend(watch_theme(session, theme));
    });
}
