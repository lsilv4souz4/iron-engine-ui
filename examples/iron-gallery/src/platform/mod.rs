//! Target-specific code of the gallery, behind `cfg` in one place.
//!
//! Pages, catalog and app are the same on desktop and web; only the small
//! pieces below differ: the hot reload
//! file watchers of the declarative page, the `--dev-state` file (desktop)
//! and the browser entry point (web). Probes (`load_probe`, `timer_probe`)
//! keep their own small `cfg` blocks since most of their code is shared.

#[cfg(not(target_arch = "wasm32"))]
pub mod dev_state;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::watch_declarative;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod web_services;
#[cfg(target_arch = "wasm32")]
pub use web_services::watch_declarative;

/// Android entry (`android_main`) of the debug package that
/// `tools/package-gallery-android.sh` assembles for `iron test --android`.
mod android;

/// Docking layout of `app`, saved through the platform's key-value storage:
/// the user-data directory on desktop and iOS, the app's private folder on
/// Android and `localStorage` on the web. One path for every target.
pub fn dock_persistence(
    app: &str,
    file: &str,
) -> Result<iron_engine_ui::docking::DockPersistenceController, String> {
    iron_engine_ui::docking::KeyValueWorkspaceStorage::for_app(
        iron_engine_ui::platform::shared(),
        app,
        file,
    )
    .map(iron_engine_ui::docking::DockPersistenceController::new)
    .map_err(|e| e.to_string())
}
