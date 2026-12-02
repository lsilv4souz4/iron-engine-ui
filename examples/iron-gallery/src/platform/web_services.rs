//! Browser side: `localStorage` and no file watchers.

use iron_engine_ui::declarative::Session;
use iron_engine_ui::docking::{DockPersistenceController, KeyValueWorkspaceStorage};

/// The browser has no user-data directory: the layout lives in
/// `localStorage` through the platform key-value contract.
pub fn dock_persistence(app: &str, file: &str) -> Result<DockPersistenceController, String> {
    KeyValueWorkspaceStorage::for_app(iron_engine_ui::platform::shared(), app, file)
        .map(DockPersistenceController::new)
        .map_err(|e| e.to_string())
}

/// The browser has no source files to watch.
pub fn watch_declarative(_session: &Session, _screen: &str, _theme: &str) {}
