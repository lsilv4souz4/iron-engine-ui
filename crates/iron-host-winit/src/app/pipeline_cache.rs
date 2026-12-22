//! Compiled pipelines kept between runs (Vulkan only). The bytes
//! live in the platform storage of the library under the adapter's key;
//! `iron-gpu-cache` validates them and makes the one `unsafe` call.
use super::*;

/// Storage area of the shared cache (one for every app of this library: the
/// data is per adapter and driver, and the shaders are the library's).
const STORE: &str = "iron-engine-ui";

/// Key of the list of renderers the app created on first use, kept next to
/// the compiled pipelines: one name per line.
#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
const RENDERERS_USED: &str = "renderers-used";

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

#[cfg(feature = "wgpu")]
pub(super) fn read_cache(key: &str) -> Option<Vec<u8>> {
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

/// Checksum of the bytes of a cache (only a wgpu device has one).
fn checksum(bytes: &[u8]) -> u64 {
    #[cfg(feature = "wgpu")]
    {
        iron_gpu_cache::checksum(bytes)
    }
    #[cfg(not(feature = "wgpu"))]
    {
        bytes.len() as u64
    }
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

    /// Pipelines compiled with the cache in this process (0 without wgpu).
    pub(super) fn pipelines_compiled() -> u64 {
        #[cfg(feature = "wgpu")]
        {
            iron_gpu_wgpu::pipelines_compiled_with_cache()
        }
        #[cfg(not(feature = "wgpu"))]
        {
            0
        }
    }

    /// The renderers this process created on first use (0 without wgpu).
    pub(super) fn renderers_used() -> u32 {
        #[cfg(feature = "wgpu")]
        {
            iron_gpu_wgpu::lazy_renderers_used()
        }
        #[cfg(not(feature = "wgpu"))]
        {
            0
        }
    }

    /// Compiles ahead, off the UI thread, the shaders of the renderers this
    /// app has needed in earlier runs, where the graphics API keeps no
    /// compiled pipelines between runs. Called after the first frame of a
    /// device: the first screen with a vector scene then finds its shaders
    /// compiled.
    pub(super) fn warm_shaders(&self) {
        #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
        {
            let Some(device) = self.gpu.as_ref().and_then(RenderDevice::shader_warm_up) else {
                return;
            };
            let warm = move || {
                let Some(bytes) = read_cache(RENDERERS_USED) else {
                    return;
                };
                let text = String::from_utf8_lossy(&bytes);
                let names: Vec<&str> = text.lines().collect();
                iron_gpu_wgpu::warm_shaders(&device, &names);
            };
            if let Err(error) =
                iron_engine_runtime::conductor::spawn_blocking("iron-shader-warm-up", warm, || {})
            {
                crate::log::log_warn!("[iron-engine-ui] shaders not compiled ahead: {error}");
            }
        }
    }

    /// Adds the renderers in `used` to the list [`Self::warm_shaders`] reads
    /// in the next run. The list only grows: what an app draws with is part
    /// of the app, not of one run of it.
    pub(super) fn note_renderers_used(&self, used: u32) {
        #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
        {
            let warms = self.gpu.as_ref().and_then(RenderDevice::shader_warm_up);
            if used == 0 || warms.is_none() {
                return;
            }
            let write = move || {
                let kept = read_cache(RENDERERS_USED).unwrap_or_default();
                let kept = String::from_utf8_lossy(&kept);
                let mut names: Vec<&str> = kept.lines().collect();
                let before = names.len();
                for name in iron_gpu_wgpu::lazy_renderer_names(used) {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                if names.len() == before {
                    return;
                }
                if let Err(error) = write_cache(RENDERERS_USED, names.join("\n").as_bytes()) {
                    crate::log::log_warn!("[iron-engine-ui] renderers used: {error}");
                }
            };
            if let Err(error) =
                iron_engine_runtime::conductor::spawn_blocking("iron-pipeline-cache", write, || {})
            {
                crate::log::log_warn!("[iron-engine-ui] renderers used: not saved: {error}");
            }
        }
        #[cfg(not(all(feature = "wgpu", not(target_arch = "wasm32"))))]
        let _ = used;
    }

    /// Writes the pipeline cache of the device to storage, off the
    /// UI thread. Called after the first frame, whenever more pipelines
    /// were compiled, and when the window hides or suspends. Bytes equal to
    /// the last ones written are not written again.
    pub(super) fn save_pipeline_cache(&mut self) {
        let started = iron_engine_core::time::Instant::now();
        let Some((key, bytes)) = self.gpu.as_ref().and_then(RenderDevice::pipeline_cache) else {
            return;
        };
        let sum = checksum(&bytes);
        if self.pipeline_cache_written == Some(sum) {
            return;
        }
        self.pipeline_cache_written = Some(sum);
        if let Some(t) = &self.telemetry {
            t.pipeline_cache_saved(bytes.len() as u64, started.elapsed().as_secs_f64() * 1e3);
        }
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
