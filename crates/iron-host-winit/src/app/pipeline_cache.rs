//! Compiled pipelines kept between runs (Vulkan only). The bytes
//! live in the platform storage of the library under the adapter's key;
//! `iron-gpu-cache` validates them and makes the one `unsafe` call.
use super::*;

/// Storage area of the shared cache (one for every app of this library: the
/// data is per adapter and driver, and the shaders are the library's).
const STORE: &str = "iron-engine-ui";

/// Where the compiled pipelines are kept between runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpuCacheStorage {
    /// The default: in the app's own data folder, in a file only the current
    /// user may open, whose owner is checked before it is read (a file another
    /// account could have written is ignored).
    #[default]
    Private,
    /// One cache for every app of this library in the user's data folder,
    /// read without an owner check (the user's own storage).
    Shared,
}

/// The project's choice and the app's name, for the device setup, which runs
/// apart from the app (one app per process).
static LOCATION: std::sync::RwLock<Option<(GpuCacheStorage, String)>> =
    std::sync::RwLock::new(None);

pub(super) fn set_location(storage: GpuCacheStorage, application: String) {
    let mut slot = LOCATION.write().unwrap_or_else(|e| e.into_inner());
    *slot = Some((storage, application));
}

fn location() -> (GpuCacheStorage, String) {
    LOCATION
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| (GpuCacheStorage::Private, default_application()))
}

/// The app's name when it gave none: its executable's name, as a portable
/// storage component (`iron-app` when there is nothing usable).
pub(super) fn default_application() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .map(|s| {
            s.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '-'
                    }
                })
                .collect::<String>()
        })
        .filter(|s| crate::platform::storage::is_portable_component(s))
        .unwrap_or_else(|| "iron-app".to_owned())
}

/// The private file of `key` on the desktop: `<data>/<app>/pipeline-cache/<key>`.
fn private_path(application: &str, key: &str) -> Option<std::path::PathBuf> {
    let family = crate::platform::shared().family;
    crate::platform::storage::DataDirStorage::new(family)
        .app_root(application)
        .ok()
        .map(|root| root.join("pipeline-cache").join(key))
}

/// Phones and the web keep each app's storage private already: the
/// app's own store; the desktop: the private file.
fn desktop() -> bool {
    !matches!(
        crate::platform::shared().family,
        crate::platform::OsFamily::Web
            | crate::platform::OsFamily::Android
            | crate::platform::OsFamily::Ios
    )
}

fn read_cache(key: &str) -> Option<Vec<u8>> {
    match location() {
        (GpuCacheStorage::Shared, _) => crate::platform::shared()
            .storage
            .open(STORE)
            .and_then(|store| store.read(key))
            .ok()
            .flatten(),
        (GpuCacheStorage::Private, app) if desktop() => {
            match iron_platform_detect::read_private_file(&private_path(&app, key)?) {
                Ok(bytes) => bytes,
                Err(error) => {
                    crate::log::log_warn!("[iron-engine-ui] pipeline cache ignored: {error}");
                    None
                }
            }
        }
        (GpuCacheStorage::Private, app) => crate::platform::shared()
            .storage
            .open(&app)
            .and_then(|store| store.read(key))
            .ok()
            .flatten(),
    }
}

fn write_cache(key: &str, bytes: &[u8]) -> Result<(), String> {
    match location() {
        (GpuCacheStorage::Shared, _) => crate::platform::shared()
            .storage
            .open(STORE)
            .and_then(|store| store.write(key, bytes))
            .map_err(|e| e.to_string()),
        (GpuCacheStorage::Private, app) if desktop() => {
            let path = private_path(&app, key).ok_or("no user data folder")?;
            iron_platform_detect::write_private_file(&path, bytes).map_err(|e| e.to_string())
        }
        (GpuCacheStorage::Private, app) => crate::platform::shared()
            .storage
            .open(&app)
            .and_then(|store| store.write(key, bytes))
            .map_err(|e| e.to_string()),
    }
}

/// Seeds the pipelines of `device` with the cache saved for this adapter, if
/// the device has `PIPELINE_CACHE`. Call before creating the renderers.
pub(super) fn load_pipeline_cache(device: &wgpu::Device, info: &wgpu::AdapterInfo) {
    // A device without a cache clears the one of the device before
    // it (a recovery onto another backend), which would keep that device.
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        iron_gpu_wgpu::clear_pipeline_cache();
        return;
    }
    let Some(key) = iron_gpu_cache::key(info) else {
        iron_gpu_wgpu::clear_pipeline_cache();
        return;
    };
    let stored = read_cache(&key);
    let cache = iron_gpu_cache::create_for(device, stored.as_deref());
    iron_gpu_wgpu::set_pipeline_cache(device, cache);
}

impl WinitApp {
    /// Where the compiled pipelines are kept between runs
    /// ([`GpuCacheStorage::Private`] unless the project chooses `Shared`).
    pub fn with_gpu_cache_storage(self, storage: GpuCacheStorage) -> Self {
        let app = match &self.saved_state {
            super::saved_state::SavedStateSetup::App(name) => name.clone(),
            _ => default_application(),
        };
        set_location(storage, app);
        self
    }

    /// Writes the pipeline cache of the device to storage, off the
    /// UI thread. Called after the first frame and when the window hides or
    /// suspends (pipelines compiled since then are kept too).
    pub(super) fn save_pipeline_cache(&self) {
        let (Some(device), Some(info)) = (&self.device, &self.gpu_adapter_info) else {
            return;
        };
        let (Some(cache), Some(key)) = (
            iron_gpu_wgpu::pipeline_cache(device),
            iron_gpu_cache::key(info),
        ) else {
            return;
        };
        let Some(data) = cache.get_data() else {
            return;
        };
        let Some(bytes) = iron_gpu_cache::encode_for(device, &data) else {
            return;
        };
        let write = move || {
            if let Err(error) = write_cache(&key, &bytes) {
                crate::log::log_warn!("[iron-engine-ui] pipeline cache: {error}");
            }
        };
        // A file write is a job of the I/O executor (counted in the
        // telemetry), not a thread of its own.
        if let Err(error) =
            iron_engine_runtime::conductor::spawn_blocking("iron-pipeline-cache", write, || {})
        {
            crate::log::log_warn!("[iron-engine-ui] pipeline cache: not saved: {error}");
        }
    }
}
