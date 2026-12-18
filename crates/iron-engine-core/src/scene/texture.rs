//! # External textures
//!
//! A [`TextureHandle`] names an RGBA8 image **premultiplied in sRGB**
//! (color in linear light multiplied by alpha and re-encoded to sRGB) kept in the
//! process-wide store. The application creates, swaps the content and releases; the scene draws with
//! [`PaintCommand::ExternalTexture`](super::PaintCommand::ExternalTexture).
//! The store knows nothing about the GPU: each renderer (native wgpu or WebGPU) keeps
//! one GPU texture per handle and, when the [`generation`](TextureHandle::generation)
//! changes, rewrites the pixels **in the same texture** if the size did not change.
//! Swapping the content 30 times per second does not allocate a new texture.
//!
//! [`TextureHandle::write`] writes into the store's own buffer, without allocating
//! when no renderer is reading the old bytes.
//!
//! Budget: at most [`MAX_TEXTURE_DIMENSION`] per side and
//! [`TEXTURE_STORE_BUDGET_BYTES`] summed over all live textures; beyond that,
//! [`TextureError::BudgetExceeded`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Maximum width or height of an external texture (WebGPU's default limit).
pub const MAX_TEXTURE_DIMENSION: u32 = 8192;
/// Sum of the pixel bytes of all live textures.
pub const TEXTURE_STORE_BUDGET_BYTES: usize = 512 * 1024 * 1024;

/// Opaque name of a texture in the process-wide store. `Copy`; the texture
/// lives until [`TextureHandle::release`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureHandle(u64);

/// Why a texture call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextureError {
    /// Zero or over [`MAX_TEXTURE_DIMENSION`].
    InvalidSize {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// `bytes.len() != width * height * 4`.
    WrongLength {
        /// Expected byte length.
        expected: usize,
        /// Actual byte length.
        actual: usize,
    },
    /// The live total would exceed [`TEXTURE_STORE_BUDGET_BYTES`].
    BudgetExceeded,
    /// The handle was released.
    Released,
    /// F7: the pixels live in an app GPU texture; use
    /// [`TextureHandle::touch`] after rendering into it.
    GpuBacked,
    /// F7: a GPU-only call on a texture with CPU pixels.
    NotGpuBacked,
    /// F7: the GPU texture format cannot be sampled as filterable float color.
    UnsupportedFormat,
    /// F7: no shared GPU device on this platform or host.
    Unsupported,
}

impl std::fmt::Display for TextureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSize { width, height } => {
                write!(f, "invalid texture size {width}x{height}")
            }
            Self::WrongLength { expected, actual } => {
                write!(f, "texture bytes: expected {expected}, got {actual}")
            }
            Self::BudgetExceeded => f.write_str("texture store budget exceeded"),
            Self::Released => f.write_str("texture was released"),
            Self::GpuBacked => f.write_str("texture pixels live on the GPU"),
            Self::NotGpuBacked => f.write_str("texture is not GPU-backed"),
            Self::UnsupportedFormat => f.write_str("unsupported GPU texture format"),
            Self::Unsupported => f.write_str("shared GPU textures are not supported here"),
        }
    }
}

impl std::error::Error for TextureError {}

/// The current contents of a texture, as a renderer reads them.
#[derive(Debug, Clone)]
pub struct TextureFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bumped by every update; a renderer re-uploads when it changes.
    pub generation: u64,
    /// Premultiplied sRGB RGBA8, rows top to bottom.
    pub pixels: Arc<Vec<u8>>,
}

#[derive(Debug)]
struct Entry {
    width: u32,
    height: u32,
    generation: u64,
    pixels: Arc<Vec<u8>>,
    /// F7: the pixels live in a GPU texture the app owns (no CPU bytes).
    gpu: bool,
}

#[derive(Debug)]
struct Store {
    next: u64,
    entries: BTreeMap<u64, Entry>,
    bytes: usize,
    created: u64,
    updates: u64,
    released: u64,
}

static STORE: Mutex<Store> = Mutex::new(Store {
    next: 1,
    entries: BTreeMap::new(),
    bytes: 0,
    created: 0,
    updates: 0,
    released: 0,
});

fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Wakers of widgets showing a texture, by texture id. Weak: a
/// dropped widget stops being called and is pruned on the next update.
///
/// Each watcher carries the counter of the thread that registered
/// it, so a write advances `dirty::marks` on the watching threads only.
type Watcher = (
    std::sync::Weak<dyn Fn() + Send + Sync>,
    Arc<std::sync::atomic::AtomicU64>,
);
type Watchers = BTreeMap<u64, Vec<Watcher>>;
static WATCHERS: Mutex<Watchers> = Mutex::new(BTreeMap::new());

iron_thread_store::thread_store! {
    /// Writes to textures watched from this thread (advances
    /// `dirty::marks` here). Shared with the store, which bumps it from the
    /// writing thread.
    static WATCHED_UPDATES: Arc<std::sync::atomic::AtomicU64> =
        Arc::new(std::sync::atomic::AtomicU64::new(0));
}

/// How many writes hit a texture that some widget of **this thread**
/// watches. Retained caches keyed by `dirty::marks` see them, so the
/// watching widget is asked. A write to a texture watched only from another
/// thread does not count here.
pub fn watched_texture_updates() -> u64 {
    WATCHED_UPDATES
        .try_with(|c| c.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(0)
}

fn notify_watchers(id: u64) {
    let wakers: Vec<Arc<dyn Fn() + Send + Sync>> = {
        let mut w = WATCHERS.lock().unwrap_or_else(|p| p.into_inner());
        let Some(list) = w.get_mut(&id) else {
            return;
        };
        list.retain(|(weak, _)| weak.strong_count() > 0);
        let live = list.iter().filter_map(|(weak, _)| weak.upgrade()).collect();
        if list.is_empty() {
            w.remove(&id);
        } else {
            // One step per watching thread, however many of its widgets
            // watch the texture.
            let mut bumped: Vec<*const std::sync::atomic::AtomicU64> = Vec::new();
            for (_, counter) in list.iter() {
                let key = Arc::as_ptr(counter);
                if !bumped.contains(&key) {
                    bumped.push(key);
                    counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
        live
    };
    for wake in wakers {
        wake();
    }
}

fn checked_len(width: u32, height: u32) -> Result<usize, TextureError> {
    if width == 0 || height == 0 || width > MAX_TEXTURE_DIMENSION || height > MAX_TEXTURE_DIMENSION
    {
        return Err(TextureError::InvalidSize { width, height });
    }
    Ok(width as usize * height as usize * 4)
}

/// Process-wide counters of the texture store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextureStoreStats {
    /// Number of live textures.
    pub live: usize,
    /// Bytes held by live textures.
    pub bytes: usize,
    /// Number of textures created so far.
    pub created: u64,
    /// Number of pixel updates applied so far.
    pub updates: u64,
    /// Number of textures released so far.
    pub released: u64,
}

/// Snapshot of the store counters.
pub fn texture_store_stats() -> TextureStoreStats {
    let s = store();
    TextureStoreStats {
        live: s.entries.len(),
        bytes: s.bytes,
        created: s.created,
        updates: s.updates,
        released: s.released,
    }
}

impl TextureHandle {
    /// New texture from premultiplied sRGB RGBA8.
    pub fn create(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, TextureError> {
        let expected = checked_len(width, height)?;
        if pixels.len() != expected {
            return Err(TextureError::WrongLength {
                expected,
                actual: pixels.len(),
            });
        }
        let mut s = store();
        if s.bytes + expected > TEXTURE_STORE_BUDGET_BYTES {
            return Err(TextureError::BudgetExceeded);
        }
        let id = s.next;
        s.next += 1;
        s.bytes += expected;
        s.created += 1;
        s.entries.insert(
            id,
            Entry {
                width,
                height,
                generation: 1,
                pixels: Arc::new(pixels),
                gpu: false,
            },
        );
        Ok(Self(id))
    }

    /// New texture sharing already premultiplied pixels (no copy).
    pub fn create_shared(
        width: u32,
        height: u32,
        pixels: Arc<Vec<u8>>,
    ) -> Result<Self, TextureError> {
        let expected = checked_len(width, height)?;
        if pixels.len() != expected {
            return Err(TextureError::WrongLength {
                expected,
                actual: pixels.len(),
            });
        }
        let mut s = store();
        if s.bytes + expected > TEXTURE_STORE_BUDGET_BYTES {
            return Err(TextureError::BudgetExceeded);
        }
        let id = s.next;
        s.next += 1;
        s.bytes += expected;
        s.created += 1;
        s.entries.insert(
            id,
            Entry {
                width,
                height,
                generation: 1,
                pixels,
                gpu: false,
            },
        );
        Ok(Self(id))
    }

    /// Replaces the contents (any size). Same size → the renderer rewrites
    /// its existing GPU texture; another size → it replaces it once.
    pub fn update(&self, width: u32, height: u32, pixels: Vec<u8>) -> Result<(), TextureError> {
        let expected = checked_len(width, height)?;
        if pixels.len() != expected {
            return Err(TextureError::WrongLength {
                expected,
                actual: pixels.len(),
            });
        }
        let mut s = store();
        let old = s
            .entries
            .get(&self.0)
            .map(|e| e.pixels.len())
            .ok_or(TextureError::Released)?;
        if s.bytes - old + expected > TEXTURE_STORE_BUDGET_BYTES {
            return Err(TextureError::BudgetExceeded);
        }
        s.bytes = s.bytes - old + expected;
        s.updates += 1;
        if let Some(e) = s.entries.get_mut(&self.0) {
            e.width = width;
            e.height = height;
            e.generation += 1;
            e.pixels = Arc::new(pixels);
            e.gpu = false;
        }
        drop(s);
        notify_watchers(self.0);
        Ok(())
    }

    /// Calls `wake` after every [`update`](Self::update) or
    /// [`write`](Self::write) of this texture (from any thread), so a widget
    /// showing it repaints only when the content changed. The store keeps a
    /// weak reference: dropping the `Arc` unregisters it. `Md3Image` does
    /// this by itself with the host wakeup.
    pub fn watch(&self, wake: &Arc<dyn Fn() + Send + Sync>) {
        let mut w = WATCHERS.lock().unwrap_or_else(|p| p.into_inner());
        let list = w.entry(self.0).or_default();
        list.retain(|(weak, _)| weak.strong_count() > 0);
        let Ok(counter) = WATCHED_UPDATES.try_with(Arc::clone) else {
            return;
        };
        list.push((Arc::downgrade(wake), counter));
    }

    /// F7: a texture whose pixels live in a GPU texture the app renders
    /// itself (on the UI's own device), so drawing it needs no upload. The
    /// store keeps only its size and generation; the renderer finds the GPU
    /// view through its own registry (`iron_gpu_wgpu::WgpuTextureExt`).
    /// [`frame`](Self::frame) is `None` for it (no CPU pixels).
    pub fn create_gpu_backed(width: u32, height: u32) -> Result<Self, TextureError> {
        checked_len(width, height)?;
        let mut s = store();
        let id = s.next;
        s.next += 1;
        s.created += 1;
        s.entries.insert(
            id,
            Entry {
                width,
                height,
                generation: 1,
                pixels: Arc::new(Vec::new()),
                gpu: true,
            },
        );
        Ok(Self(id))
    }

    /// F7: new size of a GPU-backed texture (the app swapped its texture);
    /// bumps the generation like [`touch`](Self::touch).
    pub fn resize_gpu_backed(&self, width: u32, height: u32) -> Result<(), TextureError> {
        checked_len(width, height)?;
        let mut s = store();
        let e = s.entries.get_mut(&self.0).ok_or(TextureError::Released)?;
        if !e.gpu {
            return Err(TextureError::NotGpuBacked);
        }
        e.width = width;
        e.height = height;
        e.generation += 1;
        s.updates += 1;
        drop(s);
        notify_watchers(self.0);
        Ok(())
    }

    /// F7: the app rendered new content into the GPU texture: bumps the
    /// generation and wakes the widgets showing it (one repaint, no upload,
    /// no work while nothing changes).
    pub fn touch(&self) -> Result<(), TextureError> {
        let mut s = store();
        let e = s.entries.get_mut(&self.0).ok_or(TextureError::Released)?;
        e.generation += 1;
        s.updates += 1;
        drop(s);
        notify_watchers(self.0);
        Ok(())
    }

    /// F7: `true` for a texture created by
    /// [`create_gpu_backed`](Self::create_gpu_backed).
    pub fn is_gpu_backed(&self) -> bool {
        store().entries.get(&self.0).is_some_and(|e| e.gpu)
    }

    /// Rewrites the pixels in place (same size) through `f`. No allocation
    /// unless a renderer still holds the previous bytes (then one copy).
    pub fn write(&self, f: impl FnOnce(&mut [u8])) -> Result<(), TextureError> {
        let mut s = store();
        s.updates += 1;
        let e = s.entries.get_mut(&self.0).ok_or(TextureError::Released)?;
        if e.gpu {
            return Err(TextureError::GpuBacked);
        }
        e.generation += 1;
        f(Arc::make_mut(&mut e.pixels).as_mut_slice());
        drop(s);
        notify_watchers(self.0);
        Ok(())
    }

    /// Frees the texture; renderers drop their GPU copy on their next frame.
    /// Releasing twice is harmless.
    pub fn release(self) {
        let mut s = store();
        if let Some(e) = s.entries.remove(&self.0) {
            s.bytes -= e.pixels.len();
            s.released += 1;
        }
        drop(s);
        WATCHERS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
    }

    /// `(width, height)`, `None` after release.
    pub fn size(&self) -> Option<(u32, u32)> {
        store().entries.get(&self.0).map(|e| (e.width, e.height))
    }

    /// Content generation (changes on every update), `None` after release.
    pub fn generation(&self) -> Option<u64> {
        store().entries.get(&self.0).map(|e| e.generation)
    }

    /// `true` while the texture exists.
    pub fn is_live(&self) -> bool {
        store().entries.contains_key(&self.0)
    }

    /// Current contents for a renderer (shares the bytes, no copy).
    pub fn frame(&self) -> Option<TextureFrame> {
        store()
            .entries
            .get(&self.0)
            .filter(|e| !e.gpu)
            .map(|e| TextureFrame {
                width: e.width,
                height: e.height,
                generation: e.generation,
                pixels: e.pixels.clone(),
            })
    }

    /// Raw id (diagnostics and hashing).
    pub fn id(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_update_write_release() {
        let created = TextureHandle::create(2, 1, vec![1; 8]);
        assert!(created.is_ok(), "create failed");
        let Ok(t) = created else {
            return;
        };
        assert_eq!(t.size(), Some((2, 1)));
        assert_eq!(t.generation(), Some(1));
        assert_eq!(t.update(2, 1, vec![2; 8]), Ok(()));
        assert_eq!(t.generation(), Some(2));
        assert_eq!(
            t.update(2, 1, vec![2; 7]),
            Err(TextureError::WrongLength {
                expected: 8,
                actual: 7
            })
        );
        let before = t.frame().map(|f| Arc::as_ptr(&f.pixels));
        assert_eq!(t.write(|p| p[0] = 9), Ok(()));
        // No reader held the bytes: written in place.
        assert_eq!(t.frame().map(|f| Arc::as_ptr(&f.pixels)), before);
        assert_eq!(t.frame().map(|f| f.pixels[0]), Some(9));
        assert_eq!(
            TextureHandle::create(0, 4, Vec::new()),
            Err(TextureError::InvalidSize {
                width: 0,
                height: 4
            })
        );
        t.release();
        assert!(!t.is_live());
        assert_eq!(t.update(2, 1, vec![0; 8]), Err(TextureError::Released));
        t.release();
    }

    /// A write to a watched texture advances `dirty::marks` on the
    /// thread that watches it, and on no other. Two UI threads (or two tests
    /// of one binary) must not invalidate each other's retained frame.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "needs a second thread")]
    fn a_watched_write_advances_the_marks_of_the_watching_thread_only() {
        let created = TextureHandle::create(1, 1, vec![0; 4]);
        assert!(created.is_ok(), "create failed");
        let Ok(t) = created else {
            return;
        };
        // This thread watches nothing; another thread watches `t`.
        let (ready, wait_ready) = std::sync::mpsc::channel::<()>();
        let (go, wait_go) = std::sync::mpsc::channel::<()>();
        let (done, wait_done) = std::sync::mpsc::channel::<(u64, u64)>();
        let watcher = std::thread::spawn(move || {
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
            t.watch(&wake);
            let before = crate::core::dirty::marks();
            let _ = ready.send(());
            let _ = wait_go.recv();
            let _ = done.send((before, crate::core::dirty::marks()));
        });
        let _ = wait_ready.recv();
        let here = crate::core::dirty::marks();
        assert_eq!(t.write(|p| p[0] = 1), Ok(()));
        assert_eq!(
            crate::core::dirty::marks(),
            here,
            "a thread that does not watch the texture keeps its marks"
        );
        let _ = go.send(());
        let (before, after) = wait_done.recv().unwrap_or((0, 0));
        assert_eq!(after, before + 1, "the watching thread saw the write");
        let _ = watcher.join();
        t.release();
    }
}
