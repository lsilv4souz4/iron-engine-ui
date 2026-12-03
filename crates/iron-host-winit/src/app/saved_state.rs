//! The app's saved state (`iron_engine_core::core::saved_state`) in the
//! app's own storage. Restored once in `try_run`, before the first frame;
//! saved on the I/O worker when the app goes to the background, and before
//! returning when the main window closes and when the event loop exits.
use super::*;
use iron_engine_core::core::saved_state::{self, SaveMode, SavedStateStore};

/// Key of the blob inside the app's storage.
pub const SAVED_STATE_KEY: &str = "saved-state";

/// Where [`WinitApp`] keeps the saved state.
#[derive(Clone, Default)]
pub(crate) enum SavedStateSetup {
    /// Nothing is kept: entries are restored with `None`.
    #[default]
    Off,
    /// `platform::shared().storage.open(application)`.
    App(String),
    /// A store given by the app.
    Store(Arc<dyn SavedStateStore>),
}

/// A [`SavedStateStore`] over a key of the app's key-value storage
/// (a file in the user data folder on the desktop, `localStorage` on the web).
#[derive(Clone)]
pub struct KeyValueStateStore {
    storage: Arc<dyn crate::platform::KeyValueStorage>,
}

impl KeyValueStateStore {
    /// The saved state under [`SAVED_STATE_KEY`] of `storage`.
    pub fn new(storage: Arc<dyn crate::platform::KeyValueStorage>) -> Self {
        Self { storage }
    }
}

impl std::fmt::Debug for KeyValueStateStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyValueStateStore").finish_non_exhaustive()
    }
}

impl SavedStateStore for KeyValueStateStore {
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        self.storage
            .read(SAVED_STATE_KEY)
            .map_err(|error| error.to_string())
    }
    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        self.storage
            .write(SAVED_STATE_KEY, bytes)
            .map_err(|error| error.to_string())
    }
    fn clear(&self) -> Result<(), String> {
        self.storage
            .remove(SAVED_STATE_KEY)
            .map_err(|error| error.to_string())
    }
}

impl SavedStateSetup {
    fn store(&self) -> Option<Arc<dyn SavedStateStore>> {
        match self {
            Self::Off => None,
            Self::Store(store) => Some(store.clone()),
            Self::App(application) => match crate::platform::shared().storage.open(application) {
                Ok(storage) => Some(Arc::new(KeyValueStateStore::new(storage))),
                Err(error) => {
                    log_warn!("[iron-engine-ui] saved state: {error}");
                    None
                }
            },
        }
    }
}

impl WinitApp {
    /// Keeps the state the app registers with
    /// `iron_engine_core::core::saved_state::register` in the storage of
    /// `application` (the user data folder on the desktop, `localStorage` on
    /// the web). It is restored when the app opens, before the first frame,
    /// and saved when the app goes to the background, when the main window
    /// closes and when the app exits. Without this call nothing is kept.
    pub fn with_saved_state(mut self, application: impl Into<String>) -> Self {
        self.saved_state = SavedStateSetup::App(application.into());
        self
    }

    /// Like [`with_saved_state`](Self::with_saved_state), with a store of the
    /// app's own (tests, encrypted storage).
    pub fn with_saved_state_store(mut self, store: Arc<dyn SavedStateStore>) -> Self {
        self.saved_state = SavedStateSetup::Store(store);
        self
    }

    /// Opens the store and restores the registered entries (once per run).
    pub(super) fn open_saved_state(&self) {
        saved_state::open(self.saved_state.store());
    }

    /// The app went to the background (hidden, minimized, suspended): save
    /// on the I/O worker.
    pub(super) fn save_state_in_background(&self) {
        log_save(saved_state::save(SaveMode::Background));
    }

    /// The main window closes or the loop exits: save before returning.
    pub(super) fn save_state_now(&self) {
        log_save(saved_state::save(SaveMode::Blocking));
    }
}

fn log_save(outcome: saved_state::SaveOutcome) {
    if let saved_state::SaveOutcome::Failed(error) = outcome {
        log_warn!("[iron-engine-ui] saved state: {error}");
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]
    use super::*;
    use iron_engine_core::core::saved_state::SaveOutcome;

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "reads or writes files; wasm32 has no file system"
    )]
    fn the_state_lives_in_the_app_storage_across_runs() {
        let dir = std::env::temp_dir().join(format!(
            "iron-host-saved-state-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = Arc::new(crate::platform::FileStorage::new(&dir));
        let store: Arc<dyn SavedStateStore> = Arc::new(KeyValueStateStore::new(storage.clone()));
        let run = |value: u32| {
            let store = store.clone();
            std::thread::scope(|scope| {
                scope
                    .spawn(move || {
                        let tab = iron_engine_core::core::graph::Signal::new(value);
                        let _e = saved_state::register_signal("tab", 1, &tab).unwrap();
                        let app = WinitApp::new("t", 10, 10).with_saved_state_store(store);
                        app.open_saved_state();
                        let restored = tab.get_untracked();
                        tab.set(value);
                        app.save_state_in_background();
                        saved_state::flush();
                        assert_eq!(
                            saved_state::save(SaveMode::Blocking),
                            SaveOutcome::Unchanged
                        );
                        restored
                    })
                    .join()
                    .unwrap()
            })
        };
        assert_eq!(run(5), 5); // first run: nothing saved
        assert!(dir.join(SAVED_STATE_KEY).is_file());
        assert_eq!(run(8), 5); // second run starts from the first run's value
        assert_eq!(run(0), 8);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
