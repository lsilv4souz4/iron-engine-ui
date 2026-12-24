//! # Raster image (on top of the texture)
//!
//! [`Md3Image`] shows an [`ImageSource`]: raw RGBA, PNG, BMP, JPEG or WebP
//! (feature `image-png`, own decoders from `iron_engine_core::image`; JPEG and WebP
//! through `ImageSource::encoded`) or an application
//! [`TextureHandle`] (video frames, previews updated in
//! place). Drawing is a [`PaintCommand::ExternalTexture`]: the GPU keeps one
//! texture per content and only rewrites the pixels when the generation changes.
//!
//! * **Fit** ([`Fit`]): `Cover` (fills and crops), `Contain` (fits
//!   entirely), `Fill` (stretches) and `None` (1 px = 1 dp, centered).
//! * **Shape**: `with_shape(ShapeCorner)` clips by the corners of the MD3
//!   shape tokens.
//! * **Accessibility**: `with_alt(text)` gives the `Image` role with the label;
//!   `decorative()` creates no node (the image is neither announced nor focused).
//! * **Preview** (`with_preview(true)`): click, Enter or Space
//!   open a full-screen modal. Mouse wheel or pinch zoom at the point under the
//!   cursor; `+`/`-` zoom; dragging or the arrows pan; `0` fits to the screen,
//!   `1` shows 1:1 and `F` toggles between the two; Esc, the close button or a click
//!   outside the image close it. Focus stays trapped in the preview.
//! * **One decode per content**: PNG/BMP go through
//!   `iron_engine_core::image::decode_cached` (content hash) and widgets with the
//!   same bytes share a single texture.
//! * **Decoding off the UI thread**: PNG/BMP decode and raw RGBA
//!   is premultiplied on the compute executor (`spawn_with(Traits::compute())`),
//!   except PNG/BMP up to 256 × 256 px (`INLINE_DECODE_PIXELS`),
//!   which decode on the spot so the first frame already comes out final. Apart from
//!   that, `render` only requests the load and adopts the finished result. On wasm32 the executor is inline: the
//!   load runs synchronously in `tick` (painting only marks it and wakes the host; an app
//!   texture, with nothing to decode, is adopted in the paint itself),
//!   outside `render` — a known limitation until there is a worker on wasm. Until the result arrives the box shows the
//!   `surface_container_highest` surface; completion wakes the widget through the
//!   wake-up notifier (no per-frame `tick` while waiting).
//!   Simultaneous requests for the same content share one decode
//!   (in-flight dedupe); if every interested widget is dropped
//!   before the work starts, the decode is cancelled.
//! * **Nothing goes up off screen**: the decode and the texture are only
//!   created on the first visible paint ([`PaintVisibility`]), and no
//!   texture is drawn (nor sent to the GPU) with the rectangle outside the clip.
//! * **Choice by screen density** (HTML `srcset`):
//!   [`Md3Image::with_sources`] takes an [`ImageSet`] of candidates, each
//!   with a density descriptor (`1x`, `2x`, any `f32 > 0`) or a width
//!   descriptor (`480w`, the candidate's width in image pixels). A `w`
//!   candidate's *effective density* is `w / slot`, where the slot is the
//!   widget's width in dp: the `with_size` width, else the laid-out width
//!   for a box from `with_layout_style`/`fill_parent` (the window width
//!   before the first paint), else the window width (like `sizes="100vw"`
//!   for a box that takes the image's own size). The widget shows the
//!   candidate with the smallest effective density `>=` the device scale
//!   factor ([`CssContext::scale_factor`] in `layout`,
//!   [`frame_scale_factor`](iron_engine_core::css::values::frame_scale_factor) in
//!   paint), or the densest one when none reaches it ([`ImageSet::select`]).
//!   The choice is redone only when the scale factor (or, for sets with `w`
//!   candidates, the slot) differs from the last choice: one float comparison
//!   per paint at rest, no tick, no new decode. A new candidate goes through
//!   the same path as [`Md3Image::set_source`]: the old texture is released
//!   and the next visible paint loads the new one.
//! * **Natural size in dp**: the intrinsic size is the chosen candidate's
//!   pixel size divided by its effective density, so a `2x` candidate of
//!   200 px lays out at 100 dp and [`Fit::None`] / [`PreviewMode::Actual`]
//!   show it at 100 dp (one image pixel per device pixel at scale 2). A
//!   single [`ImageSource`] is a `1x` candidate: 1 px = 1 dp, as before.
//!
//! The widget does not animate: `tick` always returns `false`. An
//! application texture that changes every frame needs something to request the frames (in the
//! gallery, the animated pattern).

use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use iron_engine_core::image::{note_image_shown, ImageShown};
use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleHasPopup, AccessibleNode,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::visibility::PaintVisibility;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind, GesturePhase};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::scene::{TextureFilter, TextureHandle};
use md3_design::shape::CornerSides;
use md3_design::tokens::shape::ShapeCorner;

/// Where the pixels come from.
#[derive(Debug, Clone)]
pub enum ImageSource {
    /// Straight (not premultiplied) RGBA8, `width * height * 4` bytes.
    Rgba {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// RGBA8 pixels (`width * height * 4` bytes).
        bytes: Arc<[u8]>,
    },
    /// A PNG file (decoded once per content).
    #[cfg(feature = "image-png")]
    Png(Arc<[u8]>),
    /// A BMP file (24/32-bit; decoded once per content).
    #[cfg(feature = "image-png")]
    Bmp(Arc<[u8]>),
    /// An encoded file of any format `iron_engine_core::image::decode` recognizes
    /// by its signature: PNG, BMP, JPEG or WebP (decoded once per content).
    #[cfg(feature = "image-png")]
    Encoded(Arc<[u8]>),
    /// A texture owned by the application (premultiplied sRGB RGBA8). The
    /// widget never releases it.
    Texture(TextureHandle),
}

impl ImageSource {
    /// Raw straight RGBA8.
    pub fn rgba(width: u32, height: u32, bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Rgba {
            width,
            height,
            bytes: bytes.into(),
        }
    }

    /// PNG file bytes.
    #[cfg(feature = "image-png")]
    pub fn png(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Png(bytes.into())
    }

    /// BMP file bytes.
    #[cfg(feature = "image-png")]
    pub fn bmp(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Bmp(bytes.into())
    }

    /// Encoded file bytes of any supported format (PNG, BMP, JPEG, WebP),
    /// recognized by signature.
    #[cfg(feature = "image-png")]
    pub fn encoded(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Encoded(bytes.into())
    }

    /// JPEG file bytes (same as [`ImageSource::encoded`]).
    #[cfg(feature = "image-png")]
    pub fn jpeg(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Encoded(bytes.into())
    }

    /// WebP file bytes: lossy, lossless, with alpha, or the first frame of
    /// an animation (same as [`ImageSource::encoded`]).
    #[cfg(feature = "image-png")]
    pub fn webp(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Encoded(bytes.into())
    }

    /// Pixel size without decoding (from the file header).
    pub fn intrinsic_size(&self) -> Option<(u32, u32)> {
        let be = |b: &[u8], at: usize| {
            b.get(at..at + 4)
                .and_then(|s| <[u8; 4]>::try_from(s).ok())
                .map(u32::from_be_bytes)
        };
        let le = |b: &[u8], at: usize| {
            b.get(at..at + 4)
                .and_then(|s| <[u8; 4]>::try_from(s).ok())
                .map(i32::from_le_bytes)
        };
        match self {
            Self::Rgba { width, height, .. } => Some((*width, *height)),
            #[cfg(feature = "image-png")]
            Self::Png(b) => Some((be(b, 16)?, be(b, 20)?)),
            #[cfg(feature = "image-png")]
            Self::Bmp(b) => Some((le(b, 18)?.unsigned_abs(), le(b, 22)?.unsigned_abs())),
            #[cfg(feature = "image-png")]
            Self::Encoded(b) => iron_engine_core::image::probe_dimensions(b),
            Self::Texture(t) => {
                let _ = (be, le);
                t.size()
            }
        }
    }
}

// ------------------------------------------------------------ density sets

/// Descriptor of one [`ImageSet`] candidate (the HTML `srcset` descriptors).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImageDescriptor {
    /// `x` descriptor: the device pixels per dp the candidate is made for
    /// (`2.0` = `2x`). Always finite and `> 0`.
    Density(f32),
    /// `w` descriptor: the candidate's width in image pixels. Its effective
    /// density is `width / slot width (dp)`. Always `> 0`.
    Width(u32),
}

impl ImageDescriptor {
    /// Effective density for a slot `slot_width_dp` dp wide. `None` for a
    /// `w` descriptor when the slot is not finite and positive.
    pub fn effective_density(self, slot_width_dp: f32) -> Option<f32> {
        match self {
            Self::Density(d) => Some(d),
            Self::Width(w) => {
                (slot_width_dp.is_finite() && slot_width_dp > 0.0).then(|| w as f32 / slot_width_dp)
            }
        }
    }
}

/// Relative tolerance of [`ImageSet::select`] when comparing an effective
/// density with the scale factor (absorbs `w / slot` rounding).
const DENSITY_TOLERANCE: f32 = 1e-4;

/// Candidates of one image at several densities (HTML `srcset`).
///
/// ```ignore
/// let set = ImageSet::new()
///     .with_density(1.0, ImageSource::png(photo_1x))
///     .with_density(2.0, ImageSource::png(photo_2x));
/// let image = Md3Image::with_sources(set);
/// ```
///
/// `x` and `w` candidates may be mixed: every candidate is compared by its
/// effective density ([`ImageDescriptor::effective_density`]). An invalid
/// descriptor (density not finite or `<= 0`, width `0`) is ignored, like a
/// browser drops it. See [`select`](Self::select) for the rule.
#[derive(Debug, Clone, Default)]
pub struct ImageSet {
    candidates: Vec<(ImageDescriptor, ImageSource)>,
}

impl From<ImageSource> for ImageSet {
    /// A single `1x` candidate.
    fn from(source: ImageSource) -> Self {
        Self::new().with_density(1.0, source)
    }
}

impl ImageSet {
    /// Empty set (an [`Md3Image`] with no candidate shows its placeholder).
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a candidate made for `density` device pixels per dp (`x`
    /// descriptor). Ignored when `density` is not finite or `<= 0`.
    pub fn with_density(mut self, density: f32, source: ImageSource) -> Self {
        self.push(ImageDescriptor::Density(density), source);
        self
    }

    /// Adds a candidate `width` image pixels wide (`w` descriptor). Ignored
    /// when `width` is `0`.
    pub fn with_width(mut self, width: u32, source: ImageSource) -> Self {
        self.push(ImageDescriptor::Width(width), source);
        self
    }

    /// Adds a candidate; returns `false` (and adds nothing) when the
    /// descriptor is invalid.
    pub fn push(&mut self, descriptor: ImageDescriptor, source: ImageSource) -> bool {
        let valid = match descriptor {
            ImageDescriptor::Density(d) => d.is_finite() && d > 0.0,
            ImageDescriptor::Width(w) => w > 0,
        };
        if valid {
            self.candidates.push((descriptor, source));
        }
        valid
    }

    /// Number of candidates.
    pub fn len(&self) -> usize {
        self.candidates.len()
    }

    /// `true` without candidates.
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }

    /// The candidates, in insertion order.
    pub fn candidates(&self) -> &[(ImageDescriptor, ImageSource)] {
        &self.candidates
    }

    /// Whether some candidate has a `w` descriptor (the choice then depends
    /// on the slot width).
    pub fn has_width_descriptors(&self) -> bool {
        self.candidates
            .iter()
            .any(|(d, _)| matches!(d, ImageDescriptor::Width(_)))
    }

    /// Index of the candidate to show at `scale_factor` device pixels per dp
    /// in a slot `slot_width_dp` dp wide, like browsers do:
    ///
    /// * the candidate with the **smallest effective density `>=`
    ///   `scale_factor`** (within a relative 0.01 %), else
    /// * the candidate with the **largest** effective density;
    /// * ties (equal effective density) keep the first added;
    /// * a `scale_factor` that is not finite or `<= 0` counts as `1.0`;
    /// * `w` candidates are skipped when the slot is not finite and positive;
    ///   if that leaves nothing, the first candidate is returned;
    /// * `None` only for an empty set.
    pub fn select(&self, scale_factor: f32, slot_width_dp: f32) -> Option<usize> {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let mut above: Option<(usize, f32)> = None;
        let mut densest: Option<(usize, f32)> = None;
        for (i, (descriptor, _)) in self.candidates.iter().enumerate() {
            let Some(d) = descriptor.effective_density(slot_width_dp) else {
                continue;
            };
            if d >= scale * (1.0 - DENSITY_TOLERANCE) && above.is_none_or(|(_, b)| d < b) {
                above = Some((i, d));
            }
            if densest.is_none_or(|(_, b)| d > b) {
                densest = Some((i, d));
            }
        }
        above
            .or(densest)
            .map(|(i, _)| i)
            .or_else(|| (!self.candidates.is_empty()).then_some(0))
    }
}

iron_thread_store::thread_store! {
    /// Candidate choices computed on this thread (diagnostics/tests).
    static PICKS: Cell<usize> = const { Cell::new(0) };
}

/// Number of times an [`Md3Image`] on this thread recomputed its density
/// choice ([`ImageSet::select`]); stays put at rest (diagnostics/tests).
pub fn image_source_picks() -> usize {
    PICKS.with(Cell::get)
}

/// How the image fills the widget box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// Covers the box, keeping the aspect ratio; the excess is cut.
    #[default]
    Cover,
    /// Fits inside the box, keeping the aspect ratio (letterbox).
    Contain,
    /// Stretches to the box.
    Fill,
    /// Natural size, centered and clipped: the pixel size divided by the
    /// chosen candidate's density (1 px = 1 dp for a plain [`ImageSource`]).
    None,
    /// `object-fit: scale-down`: `None` when the image fits, else `Contain`.
    ScaleDown,
}

/// The CSS name (`object-fit`) of [`Fit`].
pub type ImageFit = Fit;

/// `object-position` as fractions of the free space: `0.0` = start
/// (left/top), `0.5` = center (default), `1.0` = end (right/bottom). For
/// `Cover` it picks which part is cropped; for `Contain` where the bars go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageAlignment {
    /// Horizontal fraction (0 = left, 1 = right).
    pub x: f32,
    /// Vertical fraction (0 = top, 1 = bottom).
    pub y: f32,
}

impl Default for ImageAlignment {
    fn default() -> Self {
        Self::CENTER
    }
}

impl ImageAlignment {
    /// Center (`object-position: 50% 50%`).
    pub const CENTER: Self = Self { x: 0.5, y: 0.5 };
    /// Top left.
    pub const TOP_LEFT: Self = Self { x: 0.0, y: 0.0 };
    /// Top center.
    pub const TOP: Self = Self { x: 0.5, y: 0.0 };
    /// Bottom center.
    pub const BOTTOM: Self = Self { x: 0.5, y: 1.0 };
    /// Center left.
    pub const LEFT: Self = Self { x: 0.0, y: 0.5 };
    /// Center right.
    pub const RIGHT: Self = Self { x: 1.0, y: 0.5 };
    /// Bottom right.
    pub const BOTTOM_RIGHT: Self = Self { x: 1.0, y: 1.0 };

    /// Fractions, clamped to `0..=1` (non-finite = center).
    pub fn new(x: f32, y: f32) -> Self {
        let clamp = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            }
        };
        Self {
            x: clamp(x),
            y: clamp(y),
        }
    }
}

/// Destination of an `iw` x `ih` image in `bounds` for `fit`, centered.
pub fn fit_rect(fit: Fit, bounds: LayoutRect, iw: f32, ih: f32) -> LayoutRect {
    fit_rect_aligned(fit, ImageAlignment::CENTER, bounds, iw, ih)
}

/// Destination of an `iw` x `ih` image in `bounds` for `fit`, placed by
/// `align` (`object-position`). The part outside `bounds` is clipped by the
/// widget's shape.
pub fn fit_rect_aligned(
    fit: Fit,
    align: ImageAlignment,
    bounds: LayoutRect,
    iw: f32,
    ih: f32,
) -> LayoutRect {
    // NaN or infinite sizes would not pass `x <= 0.0`: reject them too.
    let positive = |v: f32| v > 0.0 && v.is_finite();
    if !(positive(iw) && positive(ih) && positive(bounds.width) && positive(bounds.height)) {
        return LayoutRect::default();
    }
    let contain = (bounds.width / iw).min(bounds.height / ih);
    let scale = match fit {
        Fit::Fill => return bounds,
        Fit::Cover => (bounds.width / iw).max(bounds.height / ih),
        Fit::Contain => contain,
        Fit::None => 1.0,
        Fit::ScaleDown => contain.min(1.0),
    };
    let (w, h) = (iw * scale, ih * scale);
    LayoutRect::new(
        bounds.x + (bounds.width - w) * align.x,
        bounds.y + (bounds.height - h) * align.y,
        w,
        h,
    )
}

// ------------------------------------------------------------ shared textures

iron_thread_store::thread_store! {
    /// Content hash → (texture, users). One texture per content.
    static SHARED: RefCell<HashMap<u64, (TextureHandle, usize)>> = RefCell::new(HashMap::new());
}

fn acquire_shared(
    key: u64,
    make: impl FnOnce() -> Result<TextureHandle, String>,
) -> Result<TextureHandle, String> {
    if let Some(t) = SHARED.with(|s| {
        s.borrow_mut().get_mut(&key).map(|e| {
            e.1 += 1;
            e.0
        })
    }) {
        return Ok(t);
    }
    let texture = make()?;
    SHARED.with(|s| s.borrow_mut().insert(key, (texture, 1)));
    Ok(texture)
}

fn release_shared(key: u64) {
    SHARED.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(e) = s.get_mut(&key) {
            e.1 -= 1;
            if e.1 == 0 {
                if let Some((t, _)) = s.remove(&key) {
                    t.release();
                }
            }
        }
    });
}

/// Number of shared image textures alive on this thread (diagnostics/tests).
pub fn shared_image_textures() -> usize {
    SHARED.with(|s| s.borrow().len())
}

// ------------------------------------------------------------ async decode

/// Waker registered by one widget on an in-flight decode.
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Decoded, premultiplied pixels or the error.
type Decoded = Result<(u32, u32, Arc<Vec<u8>>), String>;

/// One in-flight decode, shared by every widget waiting for the same content.
#[derive(Default)]
struct DecodeSlot {
    result: Option<Decoded>,
    /// Widgets to wake when done: (registration id, waker).
    wakers: Vec<(u64, Wake)>,
}

type SharedSlot = Arc<Mutex<DecodeSlot>>;

iron_thread_store::thread_store! {
    /// Content hash → in-flight decode (weak: dropped widgets cancel it).
    static INFLIGHT: RefCell<HashMap<u64, Weak<Mutex<DecodeSlot>>>> = RefCell::new(HashMap::new());
}

/// PNG/BMP up to this many pixels (256 × 256) decode inline on the first
/// visible paint; larger ones (and raw RGBA at any size) load on the compute
/// executor.
pub const INLINE_DECODE_PIXELS: u64 = 256 * 256;

static DECODE_JOBS: AtomicUsize = AtomicUsize::new(0);
static DECODE_CANCELLED: AtomicUsize = AtomicUsize::new(0);
static TICKETS: AtomicU64 = AtomicU64::new(1);

/// (decode jobs run on the compute executor, jobs cancelled because every
/// interested widget was dropped first). Diagnostics/tests.
pub fn image_decode_job_stats() -> (usize, usize) {
    (
        DECODE_JOBS.load(Ordering::Relaxed),
        DECODE_CANCELLED.load(Ordering::Relaxed),
    )
}

/// Image decodes started from this (UI) thread that have not finished yet.
/// While one runs no widget asks for frames (the decode wakes the host when
/// it lands), so a caller without a host (a test, a headless dump) reads
/// this to know the page is not settled yet. Diagnostics/tests.
pub fn image_decodes_in_flight() -> usize {
    INFLIGHT.with(|map| {
        map.borrow()
            .values()
            .filter_map(Weak::upgrade)
            .filter(|slot| lock(slot).result.is_none())
            .count()
    })
}

static PREMULTIPLY_THREAD: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);

/// Thread that premultiplied the last raw RGBA source (diagnostics/tests).
pub fn last_rgba_premultiply_thread() -> Option<std::thread::ThreadId> {
    *PREMULTIPLY_THREAD.lock().unwrap_or_else(|e| e.into_inner())
}

fn note_premultiply_thread() {
    *PREMULTIPLY_THREAD.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(std::thread::current().id());
}

fn lock(slot: &SharedSlot) -> std::sync::MutexGuard<'_, DecodeSlot> {
    slot.lock().unwrap_or_else(|e| e.into_inner())
}

/// Joins (or starts) the decode/premultiply `job` of content `key` on the
/// compute executor.
fn start_decode(key: u64, job: impl FnOnce() -> Decoded + Send + 'static) -> SharedSlot {
    if let Some(slot) = INFLIGHT.with(|m| m.borrow().get(&key).and_then(Weak::upgrade)) {
        return slot;
    }
    let slot: SharedSlot = Arc::new(Mutex::new(DecodeSlot::default()));
    INFLIGHT.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|_, w| w.strong_count() > 0);
        m.insert(key, Arc::downgrade(&slot));
    });
    let weak = Arc::downgrade(&slot);
    // detached: several widgets share one decode; the job checks the weak
    // slot itself and stops when none of them wants the result any more.
    let spawned = iron_engine_core::core::conductor::spawn_with(
        iron_engine_core::core::conductor::Traits::compute(),
        move || {
            // Every interested widget was dropped: cancel.
            let Some(slot) = weak.upgrade() else {
                DECODE_CANCELLED.fetch_add(1, Ordering::Relaxed);
                iron_engine_core::image::note_decode_cancelled();
                return;
            };
            DECODE_JOBS.fetch_add(1, Ordering::Relaxed);
            iron_engine_core::image::note_decode_job();
            let result = job();
            let wakers = {
                let mut s = lock(&slot);
                s.result = Some(result);
                std::mem::take(&mut s.wakers)
            };
            for (_, wake) in wakers {
                wake();
            }
        },
        || {},
    );
    if let Err(e) = spawned {
        lock(&slot).result = Some(Err(format!("{e:?}")));
    }
    slot
}

/// A widget's wait on a [`DecodeSlot`]; dropping it unregisters the waker.
struct Waiting {
    key: u64,
    slot: SharedSlot,
    ticket: u64,
}

impl std::fmt::Debug for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Waiting").field("key", &self.key).finish()
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let ticket = self.ticket;
        lock(&self.slot).wakers.retain(|(t, _)| *t != ticket);
    }
}

/// Turns a finished decode into the shared texture (main thread).
fn adopt(waiting: Waiting) -> Load {
    let done = lock(&waiting.slot).result.clone();
    let Some(result) = done else {
        return Load::Decoding(waiting);
    };
    let key = waiting.key;
    drop(waiting);
    let made = result.and_then(|(w, h, pixels)| {
        acquire_shared(key, || {
            TextureHandle::create_shared(w, h, pixels).map_err(|e| e.to_string())
        })
    });
    match made {
        Ok(texture) => Load::Ready {
            texture,
            shared: Some(key),
        },
        Err(e) => Load::Failed(e),
    }
}

/// Host wakeup holder (Debug without printing the closure).
#[derive(Clone, Default)]
struct WakeCell(Option<Wake>);

impl std::fmt::Debug for WakeCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WakeCell({})", self.0.is_some())
    }
}

#[derive(Debug)]
enum Load {
    /// Not decoded yet (never painted visible).
    Pending,
    /// Decoding on the compute executor; the placeholder is shown.
    Decoding(Waiting),
    Ready {
        texture: TextureHandle,
        /// Shared-texture key to release on drop; `None` for app textures.
        shared: Option<u64>,
    },
    Failed(String),
}

/// Starts loading `source`. Apart from small PNG/BMP (≤
/// [`INLINE_DECODE_PIXELS`], decoded inline), never decodes nor
/// premultiplies on the calling thread when the compute executor has
/// threads: PNG/BMP decoding and the
/// premultiplication of raw RGBA run as one background job per content
/// (deduplicated in flight), whose result `Md3Image::poll_decode` adopts
/// later. On wasm32 the executor is inline, so the job runs synchronously
/// here; the widget therefore calls this from `tick` there, never from
/// `render` (no worker-backed path exists on wasm32 yet).
fn load(source: &ImageSource, wake: Option<&Wake>) -> Load {
    type Job = Box<dyn FnOnce() -> Decoded + Send>;
    let (key, job): (u64, Job) = match source {
        ImageSource::Texture(t) => {
            return if t.is_live() {
                Load::Ready {
                    texture: *t,
                    shared: None,
                }
            } else {
                Load::Failed("texture released".into())
            }
        }
        ImageSource::Rgba {
            width,
            height,
            bytes,
        } => {
            let key = iron_engine_core::image::content_hash(bytes) ^ 0x5247_4241;
            let (width, height, bytes) = (*width, *height, bytes.clone());
            (
                key,
                Box::new(move || {
                    let image = iron_engine_core::image::RgbaImage::from_rgba(
                        width,
                        height,
                        bytes.to_vec(),
                    )
                    .map_err(|e| e.to_string())?
                    .premultiplied();
                    note_premultiply_thread();
                    Ok((image.width, image.height, Arc::new(image.pixels)))
                }),
            )
        }
        #[cfg(feature = "image-png")]
        ImageSource::Png(bytes) | ImageSource::Bmp(bytes) | ImageSource::Encoded(bytes) => {
            let key = iron_engine_core::image::content_hash(bytes);
            let bytes = bytes.clone();
            (
                key,
                Box::new(move || {
                    iron_engine_core::image::decode_cached(&bytes)
                        .map(|i| (i.width, i.height, i.pixels))
                        .map_err(|e| e.to_string())
                }),
            )
        }
    };
    // Already shown by another widget: share the texture.
    if let Some(t) = SHARED.with(|s| {
        s.borrow_mut().get_mut(&key).map(|e| {
            e.1 += 1;
            e.0
        })
    }) {
        return Load::Ready {
            texture: t,
            shared: Some(key),
        };
    }
    // Small PNG/BMP (≤ INLINE_DECODE_PIXELS) decode inline: well under a
    // millisecond, and the first frame is already final. Raw RGBA always
    // premultiplies on the executor.
    #[cfg(feature = "image-png")]
    if matches!(
        source,
        ImageSource::Png(_) | ImageSource::Bmp(_) | ImageSource::Encoded(_)
    ) && source
        .intrinsic_size()
        .is_some_and(|(w, h)| u64::from(w) * u64::from(h) <= INLINE_DECODE_PIXELS)
    {
        let made = job().and_then(|(w, h, pixels)| {
            acquire_shared(key, || {
                TextureHandle::create_shared(w, h, pixels).map_err(|e| e.to_string())
            })
        });
        return match made {
            Ok(texture) => Load::Ready {
                texture,
                shared: Some(key),
            },
            Err(e) => Load::Failed(e),
        };
    }
    let slot = start_decode(key, job);
    let ticket = TICKETS.fetch_add(1, Ordering::Relaxed);
    if let Some(wake) = wake {
        let mut s = lock(&slot);
        if s.result.is_none() {
            s.wakers.push((ticket, wake.clone()));
        }
    }
    // Inline executor (wasm32) or already finished: adopt now.
    adopt(Waiting { key, slot, ticket })
}

// ------------------------------------------------------------------ preview

/// Zoom limits of the preview (scale, 1.0 = 1 px per dp).
pub const PREVIEW_MIN_ZOOM: f32 = 0.05;
/// Maximum zoom factor of the preview.
pub const PREVIEW_MAX_ZOOM: f32 = 32.0;
/// Multiplier of one `+`/`-` step.
pub const PREVIEW_ZOOM_STEP: f32 = 1.25;
/// Pan of one arrow press (dp).
pub const PREVIEW_PAN_STEP: f32 = 48.0;

/// Zoom mode of the preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMode {
    /// Whole image fits the window.
    Fit,
    /// Natural size (1 px = 1 dp for a `1x` image; see [`Fit::None`]).
    Actual,
    /// Zoomed or panned by the user.
    Custom,
}

#[derive(Debug, Clone, Copy)]
struct Preview {
    open: bool,
    mode: PreviewMode,
    zoom: f32,
    pan: (f32, f32),
    drag: Option<(f32, f32, (f32, f32))>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            open: false,
            mode: PreviewMode::Fit,
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag: None,
        }
    }
}

/// Raster image. `Image` role with `alt`, or no node when decorative.
#[derive(Debug)]
pub struct Md3Image {
    /// Widget identifier.
    pub id: WidgetId,
    preview_id: WidgetId,
    strings: &'static UiStrings,
    /// Metrics of the last layout; the margin and the close button of the
    /// preview come from the theme.
    metrics: UiMetrics,
    /// The candidates (a plain source is one `1x` candidate).
    sources: ImageSet,
    /// Index of the shown candidate in `sources`.
    chosen: Cell<usize>,
    /// Effective density of the shown candidate (image px per dp).
    density: Cell<f32>,
    /// (scale factor, slot width) of the last choice; the choice is
    /// redone only when this changes.
    picked_for: Cell<Option<(f32, f32)>>,
    /// Width of the last visible paint (slot of `w` candidates in a
    /// box given by `layout_style`).
    painted_width: Cell<Option<f32>>,
    /// Window width of the last layout (slot of `w` candidates in a
    /// box that takes the image's own size).
    layout_viewport_width: Cell<f32>,
    fit: Fit,
    /// `object-position`.
    alignment: ImageAlignment,
    /// Box style that replaces the intrinsic size.
    layout_style: Option<FlexDivStyle>,
    corner: ShapeCorner,
    alt: Option<String>,
    preview_enabled: bool,
    size: Option<(f32, f32)>,
    visibility: PaintVisibility,
    state: RefCell<Load>,
    preview: Preview,
    focused: bool,
    /// Window viewport seen by the last overlay paint/hit pass.
    viewport: Cell<LayoutRect>,
    /// Host wakeup, called when a background decode finishes.
    wake: WakeCell,
    /// Generation of the app texture at the last paint.
    painted_generation: Cell<Option<u64>>,
    /// Waker registered with the texture store (only held here).
    texture_wake: RefCell<WakeCell>,
    /// wasm32: a visible paint asked for the load; `tick` performs it.
    #[cfg(target_arch = "wasm32")]
    load_requested: Cell<bool>,
    /// What the last visible paint showed (telemetry `images`).
    shown: Cell<ImageShown>,
    /// Marks and retained-layout annotation (leaf). Layout depends only
    /// on the size and the font (the header gives the intrinsic size), never on the
    /// decode.
    retained: Retained,
}

impl Md3Image {
    /// Creates an image widget from `source` (a single `1x` candidate).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(source: ImageSource) -> Self {
        Self::with_sources(ImageSet::from(source))
    }

    /// Creates an image widget that shows the candidate of `sources`
    /// that fits the screen density ([`ImageSet::select`]), choosing again
    /// when the scale factor changes. An empty set shows the placeholder.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_sources(sources: ImageSet) -> Self {
        let density = Self::first_density(&sources);
        Self {
            id: WidgetId::next(),
            preview_id: WidgetId::next(),
            strings: UiStrings::of(Locale::default()),
            metrics: UiMetrics::default(),
            sources,
            chosen: Cell::new(0),
            density: Cell::new(density),
            picked_for: Cell::new(None),
            painted_width: Cell::new(None),
            layout_viewport_width: Cell::new(CssContext::default().viewport_width),
            fit: Fit::Cover,
            alignment: ImageAlignment::CENTER,
            layout_style: None,
            corner: ShapeCorner::None,
            alt: None,
            preview_enabled: false,
            size: None,
            visibility: PaintVisibility::pessimistic(),
            state: RefCell::new(Load::Pending),
            preview: Preview::default(),
            focused: false,
            viewport: Cell::new(LayoutRect::default()),
            wake: WakeCell::default(),
            painted_generation: Cell::new(None),
            texture_wake: RefCell::new(WakeCell::default()),
            #[cfg(target_arch = "wasm32")]
            load_requested: Cell::new(false),
            shown: Cell::new(ImageShown::Nothing),
            retained: Retained::new(),
        }
    }

    with_id_builder!();

    /// Sets how the image fits its box.
    pub fn with_fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }

    /// Corner of the MD3 shape scale (`ShapeCorner::Full` = pill/circle).
    pub fn with_shape(mut self, corner: ShapeCorner) -> Self {
        self.corner = corner;
        self
    }

    /// Text alternative: role `Image` with this label.
    pub fn with_alt(mut self, alt: impl Into<String>) -> Self {
        self.alt = Some(alt.into());
        self
    }

    /// Decorative image: no accessibility node and no keyboard focus.
    pub fn decorative(mut self) -> Self {
        self.alt = None;
        self
    }

    /// Click/Enter opens the zoomable preview.
    pub fn with_preview(mut self, enabled: bool) -> Self {
        self.preview_enabled = enabled;
        self
    }

    /// Box size in dp (default: the image's pixel size as dp).
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.size = Some((width.max(0.0), height.max(0.0)));
        self
    }

    /// `object-position` of the image inside its box (default center).
    pub fn with_alignment(mut self, alignment: ImageAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Fills the parent (`width: 100%`, `height: 100%`, `flex-grow:
    /// 1`, minimums 0) without reading the image's intrinsic size, so it
    /// works before decoding and for app textures that change size. Combine
    /// with [`with_fit`](Self::with_fit) and [`with_alignment`](Self::with_alignment).
    pub fn fill_parent(self) -> Self {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_flex_grow(1.0);
        style.min_width = CssValue::Px(0.0);
        style.min_height = CssValue::Px(0.0);
        self.with_layout_style(style)
    }

    /// Box given entirely by `style` (for example a flex-grow item or
    /// a percentage size); the intrinsic size is not used.
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.layout_style = Some(style);
        self
    }

    /// Current alignment.
    pub fn alignment(&self) -> ImageAlignment {
        self.alignment
    }

    /// Changes the fit after mounting (repaints).
    pub fn set_fit(&mut self, fit: Fit) {
        if self.fit != fit {
            self.fit = fit;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Changes the alignment after mounting (repaints).
    pub fn set_alignment(&mut self, alignment: ImageAlignment) {
        if self.alignment != alignment {
            self.alignment = alignment;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Replaces the source (a single `1x` candidate); the next visible paint
    /// loads it.
    pub fn set_source(&mut self, source: ImageSource) {
        self.set_sources(ImageSet::from(source));
    }

    /// Replaces the candidates; the next layout/paint chooses one
    /// and the next visible paint loads it.
    pub fn set_sources(&mut self, sources: ImageSet) {
        self.unload();
        self.density.set(Self::first_density(&sources));
        self.sources = sources;
        self.chosen.set(0);
        self.picked_for.set(None);
        self.painted_generation.set(None);
        self.watch_texture();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// The candidates.
    pub fn sources(&self) -> &ImageSet {
        &self.sources
    }

    /// Index in [`sources`](Self::sources) of the candidate shown
    /// (`None` for an empty set).
    pub fn chosen_source(&self) -> Option<usize> {
        let i = self.chosen.get();
        (i < self.sources.len()).then_some(i)
    }

    /// Effective density (image pixels per dp) of the candidate
    /// shown; `1.0` for a plain [`ImageSource`].
    pub fn source_density(&self) -> f32 {
        self.density.get()
    }

    /// The source being shown (the chosen candidate).
    fn source(&self) -> Option<&ImageSource> {
        self.sources
            .candidates
            .get(self.chosen.get())
            .map(|(_, s)| s)
    }

    /// Density of the first candidate before any choice (a `w` candidate
    /// counts as 1.0 until the slot is known).
    fn first_density(sources: &ImageSet) -> f32 {
        match sources.candidates.first() {
            Some((ImageDescriptor::Density(d), _)) => *d,
            _ => 1.0,
        }
    }

    /// Slot width (dp) of `w` candidates.
    fn slot_width(&self) -> f32 {
        if let Some((w, _)) = self.size {
            return w;
        }
        if self.layout_style.is_some() {
            if let Some(w) = self.painted_width.get() {
                return w;
            }
        }
        self.layout_viewport_width.get()
    }

    /// Chooses the candidate for `scale` when the scale (or the
    /// slot, for sets with `w` candidates) differs from the last choice.
    /// A new candidate goes through the `set_source` path: the old texture
    /// is released and the next visible paint loads the new one.
    fn repick(&self, scale: f32) {
        let by_width = self.sources.has_width_descriptors();
        if self.sources.len() <= 1 && !by_width {
            // At most one `x` candidate: nothing to choose.
            return;
        }
        let slot = if by_width { self.slot_width() } else { 0.0 };
        if self.picked_for.get() == Some((scale, slot)) {
            return;
        }
        self.picked_for.set(Some((scale, slot)));
        PICKS.with(|p| p.set(p.get() + 1));
        let Some(index) = self.sources.select(scale, slot) else {
            return;
        };
        let density = self
            .sources
            .candidates
            .get(index)
            .and_then(|(d, _)| d.effective_density(slot))
            .unwrap_or(1.0);
        let moved = index != self.chosen.get();
        if moved || density != self.density.get() {
            self.density.set(density);
            // The natural size (px / density) changed; only a box that
            // takes the image's own size must lay out again.
            let marks = if self.size.is_none() && self.layout_style.is_none() {
                Dirty::LAYOUT | Dirty::PAINT
            } else {
                Dirty::PAINT
            };
            self.retained.mark(marks);
        }
        if moved {
            self.unload();
            self.chosen.set(index);
            self.painted_generation.set(None);
            self.watch_texture();
            #[cfg(target_arch = "wasm32")]
            self.load_requested.set(false);
        }
    }

    /// An app texture (video frame) whose generation moved since the
    /// last paint. Read only when the host steps (never per idle frame).
    fn texture_changed(&self) -> bool {
        let Some(ImageSource::Texture(texture)) = self.source() else {
            return false;
        };
        self.painted_generation
            .get()
            .is_some_and(|painted| texture.generation() != Some(painted))
    }

    /// Registers a waker with the texture store, so `update`/`write`
    /// of the app texture wake the host (the widget then repaints once).
    fn watch_texture(&self) {
        let (Some(ImageSource::Texture(texture)), Some(host)) =
            (self.source(), self.wake.0.clone())
        else {
            *self.texture_wake.borrow_mut() = WakeCell::default();
            return;
        };
        let wake: Wake = Arc::new(move || host());
        texture.watch(&wake);
        *self.texture_wake.borrow_mut() = WakeCell(Some(wake));
    }

    /// Current fit mode.
    pub fn fit(&self) -> Fit {
        self.fit
    }

    /// Whether the image is marked as decorative.
    pub fn is_decorative(&self) -> bool {
        self.alt.is_none()
    }

    /// The texture once loaded (after the first visible paint).
    pub fn texture(&self) -> Option<TextureHandle> {
        match &*self.state.borrow() {
            Load::Ready { texture, .. } => Some(*texture),
            _ => None,
        }
    }

    /// Decoding/loading error, if the source could not be shown.
    pub fn error(&self) -> Option<String> {
        match &*self.state.borrow() {
            Load::Failed(e) => Some(e.clone()),
            _ => None,
        }
    }

    /// Whether the preview overlay is open.
    pub fn is_preview_open(&self) -> bool {
        self.preview.open
    }

    /// Current preview zoom (1.0 = 1 px per dp) and mode.
    pub fn preview_zoom(&self) -> (f32, PreviewMode) {
        (self.preview.zoom, self.preview.mode)
    }

    /// Current pan offset of the preview.
    pub fn preview_pan(&self) -> (f32, f32) {
        self.preview.pan
    }

    /// Opens the preview overlay.
    pub fn open_preview(&mut self) {
        self.retained.mark(Dirty::PAINT);
        if !self.preview_enabled {
            return;
        }
        self.ensure_loaded();
        self.preview = Preview {
            open: true,
            ..Preview::default()
        };
        self.set_mode(PreviewMode::Fit);
    }

    /// Closes the preview overlay.
    pub fn close_preview(&mut self) {
        self.retained.mark(Dirty::PAINT);
        self.preview.open = false;
        self.preview.drag = None;
    }

    fn unload(&self) {
        if let Load::Ready {
            shared: Some(key), ..
        } = self.state.replace(Load::Pending)
        {
            release_shared(key);
        }
    }

    fn ensure_loaded(&self) {
        if !matches!(&*self.state.borrow(), Load::Pending) {
            return;
        }
        if let Some(source) = self.source() {
            let loaded = load(source, self.wake.0.as_ref());
            *self.state.borrow_mut() = loaded;
        }
    }

    /// Adopts a finished background decode. `true` when the state changed.
    fn poll_decode(&self) -> bool {
        let ready = match &*self.state.borrow() {
            Load::Decoding(w) => lock(&w.slot).result.is_some(),
            _ => false,
        };
        if !ready {
            return false;
        }
        if let Load::Decoding(w) = self.state.replace(Load::Pending) {
            *self.state.borrow_mut() = adopt(w);
        }
        true
    }

    /// `true` while the image decodes on the compute executor.
    pub fn is_decoding(&self) -> bool {
        matches!(&*self.state.borrow(), Load::Decoding(_))
    }

    /// Natural size in dp: pixel size / effective density of the candidate.
    fn image_size(&self) -> Option<(f32, f32)> {
        let size = match &*self.state.borrow() {
            Load::Ready { texture, .. } => texture.size(),
            _ => self.source().and_then(ImageSource::intrinsic_size),
        };
        self.to_dp(size)
    }

    fn to_dp(&self, size: Option<(u32, u32)>) -> Option<(f32, f32)> {
        let d = self.density.get();
        size.map(|(w, h)| (w as f32 / d, h as f32 / d))
    }

    fn radii(&self, theme: &ThemeManager, bounds: LayoutRect) -> [f32; 4] {
        theme
            .tokens()
            .shape
            .radii(
                self.corner,
                CornerSides::All,
                bounds.width.min(bounds.height),
            )
            .to_array()
    }

    fn texture_command(
        &self,
        rect: LayoutRect,
        shape: LayoutRect,
        radii: [f32; 4],
        clip: LayoutRect,
        filter: TextureFilter,
    ) -> Option<PaintCommand> {
        let texture = self.texture()?;
        let generation = texture.generation()?;
        self.painted_generation.set(Some(generation));
        if rect.intersect(shape).intersect(clip).is_empty() {
            return None;
        }
        Some(PaintCommand::ExternalTexture {
            texture,
            generation,
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            shape,
            radii,
            clip,
            opacity: 1.0,
            filter,
        })
    }

    // --- preview geometry

    fn fit_zoom(&self, viewport: LayoutRect) -> f32 {
        let Some((iw, ih)) = self.image_size() else {
            return 1.0;
        };
        let margin = self.metrics.components().image_preview.margin;
        let w = (viewport.width - 2.0 * margin).max(1.0);
        let h = (viewport.height - 2.0 * margin).max(1.0);
        (w / iw)
            .min(h / ih)
            .clamp(PREVIEW_MIN_ZOOM, PREVIEW_MAX_ZOOM)
    }

    fn set_mode(&mut self, mode: PreviewMode) {
        self.preview.mode = mode;
        self.preview.pan = (0.0, 0.0);
        self.preview.zoom = match mode {
            PreviewMode::Actual => 1.0,
            _ => self.fit_zoom(self.viewport.get()),
        };
    }

    /// Zooms by `factor` keeping the point `(x, y)` (window dp) fixed.
    fn zoom_at(&mut self, factor: f32, at: Option<(f32, f32)>) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let old = self.preview.zoom;
        let new = (old * factor).clamp(PREVIEW_MIN_ZOOM, PREVIEW_MAX_ZOOM);
        let v = self.viewport.get();
        let (cx, cy) = (v.x + v.width * 0.5, v.y + v.height * 0.5);
        let (ax, ay) = at.unwrap_or((cx, cy));
        let ratio = new / old;
        let (px, py) = self.preview.pan;
        // The image point under the anchor stays under it.
        self.preview.pan = (
            ax - cx - (ax - cx - px) * ratio,
            ay - cy - (ay - cy - py) * ratio,
        );
        self.preview.zoom = new;
        self.preview.mode = PreviewMode::Custom;
    }

    fn preview_image_rect(&self, viewport: LayoutRect) -> LayoutRect {
        let Some((iw, ih)) = self.image_size() else {
            return LayoutRect::default();
        };
        let z = self.preview.zoom;
        let (w, h) = (iw * z, ih * z);
        LayoutRect::new(
            viewport.x + (viewport.width - w) * 0.5 + self.preview.pan.0,
            viewport.y + (viewport.height - h) * 0.5 + self.preview.pan.1,
            w,
            h,
        )
    }

    fn close_rect(&self, viewport: LayoutRect) -> LayoutRect {
        let size = self.metrics.components().image_preview.close;
        LayoutRect::new(
            viewport.x + viewport.width - size - 16.0,
            viewport.y + 16.0,
            size,
            size,
        )
    }

    fn preview_event(&mut self, event: &DomEvent) -> EventResponse {
        let v = self.viewport.get();
        match &event.kind {
            DomEventKind::KeyDown { key_code, .. } => {
                match (*key_code, KeyCode::from_vk(*key_code)) {
                    (_, Some(KeyCode::Escape)) => self.close_preview(),
                    // '+', '=', numpad +, OEM plus.
                    (vk::Execute | vk::FirefoxEqual | vk::NumpadAdd | vk::Equal, _) => {
                        self.zoom_at(PREVIEW_ZOOM_STEP, None)
                    }
                    // '-', numpad -, OEM minus.
                    (vk::Insert | vk::NumpadSubtract | vk::Minus, _) => {
                        self.zoom_at(1.0 / PREVIEW_ZOOM_STEP, None)
                    }
                    (_, Some(KeyCode::Digit0)) => self.set_mode(PreviewMode::Fit),
                    (_, Some(KeyCode::Digit1)) => self.set_mode(PreviewMode::Actual),
                    (_, Some(KeyCode::F)) => {
                        let next = if self.preview.mode == PreviewMode::Fit {
                            PreviewMode::Actual
                        } else {
                            PreviewMode::Fit
                        };
                        self.set_mode(next);
                    }
                    (
                        _,
                        Some(
                            k @ (KeyCode::ArrowLeft
                            | KeyCode::ArrowRight
                            | KeyCode::ArrowUp
                            | KeyCode::ArrowDown),
                        ),
                    ) => {
                        let (dx, dy) = match k {
                            KeyCode::ArrowLeft => (PREVIEW_PAN_STEP, 0.0),
                            KeyCode::ArrowRight => (-PREVIEW_PAN_STEP, 0.0),
                            KeyCode::ArrowUp => (0.0, PREVIEW_PAN_STEP),
                            _ => (0.0, -PREVIEW_PAN_STEP),
                        };
                        self.preview.pan.0 += dx;
                        self.preview.pan.1 += dy;
                        self.preview.mode = PreviewMode::Custom;
                    }
                    // Tab stays in the trap; other keys never reach the page.
                    _ => {}
                }
                EventResponse::Consumed
            }
            DomEventKind::Wheel { .. } => {
                // Up goes nearer.
                let (_, down) = event.kind.wheel_travel().unwrap_or_default();
                if down == 0.0 {
                    return EventResponse::Consumed;
                }
                let factor = 1.0015f32.powf(-down.clamp(-600.0, 600.0));
                self.zoom_at(factor, Some((event.client_x, event.client_y)));
                EventResponse::Consumed
            }
            DomEventKind::Pinch {
                scale, x, y, phase, ..
            } => {
                if matches!(phase, GesturePhase::Moved | GesturePhase::Started) {
                    self.zoom_at(*scale, Some((*x, *y)));
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerDown { x, y, .. } => {
                if self.preview_image_rect(v).contains_point(*x, *y) {
                    self.preview.drag = Some((*x, *y, self.preview.pan));
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, y } => match self.preview.drag {
                Some((sx, sy, (px, py))) => {
                    self.preview.pan = (px + x - sx, py + y - sy);
                    self.preview.mode = PreviewMode::Custom;
                    EventResponse::Consumed
                }
                // Hovering the scrim changes nothing: no frame.
                None => EventResponse::Ignored,
            },
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                self.preview.drag = None;
                EventResponse::Consumed
            }
            DomEventKind::Click => {
                let (x, y) = (event.client_x, event.client_y);
                if self.close_rect(v).contains_point(x, y)
                    || !self.preview_image_rect(v).contains_point(x, y)
                {
                    self.close_preview();
                }
                EventResponse::Consumed
            }
            DomEventKind::DoubleClick => {
                let next = if self.preview.mode == PreviewMode::Actual {
                    PreviewMode::Fit
                } else {
                    PreviewMode::Actual
                };
                self.set_mode(next);
                EventResponse::Consumed
            }
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Consumed
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Consumed
            }
            DomEventKind::PointerEnter | DomEventKind::PointerLeave => EventResponse::Ignored,
            _ => EventResponse::Consumed,
        }
    }
}

impl Drop for Md3Image {
    fn drop(&mut self) {
        note_image_shown(self.shown.replace(ImageShown::Nothing), ImageShown::Nothing);
        self.unload();
    }
}

impl Widget for Md3Image {
    fn ignores_position(&self) -> bool {
        true
    }
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.preview_enabled && !self.is_decorative()
    }

    fn is_hit_testable(&self) -> bool {
        self.preview_enabled
    }

    fn requires_ordered_paint(&self) -> bool {
        true
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn has_open_popup(&self) -> bool {
        self.preview.open
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// Idle when nothing was marked and no decode/load is in progress
    /// (the end of the decode arrives through `tick`).
    fn tick_idle(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        let loading = self.load_requested.get();
        #[cfg(not(target_arch = "wasm32"))]
        let loading = false;
        !self.retained.flags().needs_tick()
            && !loading
            && !self.is_decoding()
            && !self.texture_changed()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        if self.metrics != ctx.ui_metrics {
            self.metrics = ctx.ui_metrics;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.layout_viewport_width.set(ctx.viewport_width);
        self.repick(ctx.scale_factor);
        let style = if let Some(style) = &self.layout_style {
            // The parent decides the box; the intrinsic size is not read.
            style.clone()
        } else {
            let (w, h) = self
                .size
                .or_else(|| self.to_dp(self.source().and_then(ImageSource::intrinsic_size)))
                .unwrap_or((0.0, 0.0));
            let mut style = FlexDivStyle::col()
                .with_width(CssValue::Dp(w))
                .with_height(CssValue::Dp(h));
            style.flex_shrink = 0.0;
            style
        };
        self.viewport.set(LayoutRect::new(
            0.0,
            0.0,
            ctx.viewport_width,
            ctx.viewport_height,
        ));
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.visibility.note(rect, clip);
        if rect.intersect(clip).is_empty() {
            return;
        }
        // A scale change (window moved to another monitor) picks
        // another candidate; at rest this is one comparison.
        self.painted_width.set(Some(rect.width));
        self.repick(iron_engine_core::css::values::frame_scale_factor());
        // First visible paint: request the load (one background job per
        // content; never decoded here) or adopt a finished one.
        #[cfg(not(target_arch = "wasm32"))]
        self.ensure_loaded();
        #[cfg(target_arch = "wasm32")]
        if matches!(self.source(), Some(ImageSource::Texture(_))) {
            // An app texture has nothing to decode: it is adopted here, as on
            // the other targets. Waiting for a `tick` left a tree rebuilt on
            // every frame (a video preview) on the placeholder for good.
            self.ensure_loaded();
        } else if matches!(&*self.state.borrow(), Load::Pending)
            && !self.load_requested.replace(true)
        {
            // Inline executor: load synchronously in the next `tick`.
            if let Some(wake) = &self.wake.0 {
                wake();
            }
        }
        self.poll_decode();
        let shown = if self.texture().is_some() {
            ImageShown::Image
        } else if matches!(&*self.state.borrow(), Load::Failed(_)) {
            ImageShown::Failed
        } else {
            ImageShown::Waiting
        };
        note_image_shown(self.shown.replace(shown), shown);
        if self.texture().is_none() {
            // Placeholder while there is nothing to show (or on error).
            out.push(GpuPrimitiveInstance {
                bounds: rect.to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: self.radii(theme, rect),
                bg_color: theme
                    .scheme()
                    .surface_container_highest
                    .to_linear_f32_rgba(),
                ..Default::default()
            });
        }
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<PaintCommand>,
    ) {
        if !overlay {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
            if let Some((iw, ih)) = self.image_size() {
                let dest = fit_rect_aligned(self.fit, self.alignment, rect, iw, ih);
                if let Some(command) = self.texture_command(
                    dest,
                    rect,
                    self.radii(theme, rect),
                    clip,
                    TextureFilter::Linear,
                ) {
                    out.push(command);
                }
            }
            return;
        }
        if !self.preview.open {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
            return;
        }
        // `render_overlay` emitted [scrim, close button]: the image goes
        // between them, the button and the labels on top.
        let image = self.preview_image_rect(clip);
        let filter = if self.preview.zoom >= 2.0 {
            TextureFilter::Nearest
        } else {
            TextureFilter::Linear
        };
        let split = primitives.len().saturating_sub(1);
        iron_engine_core::scene::paint::append_paint(
            out,
            primitives.get(..split).unwrap_or(&[]),
            &[],
        );
        if let Some(command) = self.texture_command(image, image, [0.0; 4], clip, filter) {
            out.push(command);
        }
        iron_engine_core::scene::paint::append_paint(
            out,
            primitives.get(split..).unwrap_or(&[]),
            text,
        );
    }

    fn render_overlay(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.preview.open {
            return;
        }
        self.viewport.set(clip);
        out.push(crate::widget_kit::overlay_core::scrim(clip, 0.86));
        let s = theme.scheme();
        let close = self.close_rect(clip);
        out.push(GpuPrimitiveInstance {
            bounds: close.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [close.width * 0.5; 4],
            bg_color: s.surface_container_highest.to_linear_f32_rgba(),
            ..Default::default()
        });
    }

    fn render_overlay_text(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.preview.open {
            return;
        }
        let s = theme.scheme();
        let close = self.close_rect(clip);
        out.push(TextDrawCommand::icon(
            md3_icons::Md3IconPaths::CLOSE,
            close.x + (close.width - 24.0) * 0.5,
            close.y + (close.height - 24.0) * 0.5,
            24,
            s.on_surface.to_linear_f32_rgba(),
            close.to_array(),
        ));
        let label = format!("{:.0} %", self.preview.zoom * 100.0);
        out.push(TextDrawCommand::text(
            label,
            clip.x + 24.0,
            clip.y + 40.0,
            14,
            [1.0, 1.0, 1.0, 0.92],
            clip.to_array(),
        ));
    }

    fn collect_overlay_hit_boxes(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        if !self.preview.open {
            return;
        }
        self.viewport.set(clip);
        hits.push(WidgetHitBox {
            geometry: None,
            id: self.id,
            rect: clip,
            clip,
            z_layer: u32::MAX / 2,
            is_focusable: false,
        });
    }

    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        self.preview.open.then(|| KeyboardFocusScope {
            owner: self.id,
            members: vec![self.id],
        })
    }

    fn dismiss_active_modal(&mut self) -> bool {
        if self.preview.open {
            self.close_preview();
            return true;
        }
        false
    }

    fn handle_global_shortcut(&mut self, _: &DomEvent, _: &LayoutBoxes) -> EventResponse {
        if self.preview.open {
            EventResponse::Consumed
        } else {
            EventResponse::Ignored
        }
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.preview.drag.map(|_| self.id)
    }

    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        // Focus and preview state change here; the paint is retained otherwise.
        self.retained.mark(Dirty::PAINT);
        if self.preview.open {
            return self.preview_event(event);
        }
        match &event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Ignored
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Ignored
            }
            DomEventKind::Click if self.preview_enabled => {
                self.open_preview();
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { key_code, .. } if self.preview_enabled => {
                match KeyCode::from_vk(*key_code) {
                    Some(KeyCode::Enter | KeyCode::Space) => {
                        // A held Enter or Space opens it once.
                        if crate::widget_kit::expressive_support::is_activation_key(event) {
                            self.open_preview();
                        }
                        EventResponse::Consumed
                    }
                    _ => EventResponse::Ignored,
                }
            }
            _ => EventResponse::Ignored,
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let alt = self.alt.as_ref()?;
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Image, rect)
            .with_label(alt.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused);
        if self.preview_enabled {
            node = node
                .with_has_popup(AccessibleHasPopup::Dialog)
                .with_expanded(self.preview.open)
                .with_description(Some(self.strings.image_enter_hint.into()));
        }
        if let Some(error) = self.error() {
            node = node.with_description(Some(fill(
                self.strings.image_unavailable_template,
                &[&error],
            )));
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, _: LayoutRect) -> Vec<AccessibleNode> {
        if !self.preview.open {
            return Vec::new();
        }
        let label = match &self.alt {
            Some(alt) => fill(self.strings.image_preview_template, &[alt.as_str()]),
            None => self.strings.image_preview_default.into(),
        };
        vec![AccessibleNode::new(
            self.preview_id,
            AccessibilityRole::Dialog,
            self.viewport.get(),
        )
        .with_label(label)
        .with_value(fill(
            self.strings.image_zoom_template,
            &[&format!("{:.0}", self.preview.zoom * 100.0)],
        ))
        .with_description(Some(self.strings.image_keys_help.into()))]
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = WakeCell(Some(wake.clone()));
        self.watch_texture();
        if let Load::Decoding(w) = &*self.state.borrow() {
            let mut s = lock(&w.slot);
            if s.result.is_none() && !s.wakers.iter().any(|(t, _)| *t == w.ticket) {
                s.wakers.push((w.ticket, wake));
            }
        }
    }

    fn tick(&mut self, _: f32) -> bool {
        if self.texture_changed() {
            // The app rewrote the texture: repaint once with the new
            // generation (the store woke the host).
            self.retained.mark(Dirty::PAINT);
            self.painted_generation.set(None);
            return true;
        }
        // Only changes state after the decode's wakeup; never asks for frames.
        #[cfg(target_arch = "wasm32")]
        if self.load_requested.replace(false) && matches!(&*self.state.borrow(), Load::Pending) {
            self.ensure_loaded();
            return true;
        }
        self.poll_decode()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32) -> ImageSource {
        ImageSource::rgba(w, h, vec![255u8; (w * h * 4) as usize])
    }

    fn x_set() -> ImageSet {
        ImageSet::new()
            .with_density(1.0, solid(1, 1))
            .with_density(2.0, solid(2, 2))
            .with_density(3.0, solid(3, 3))
    }

    #[test]
    fn x_descriptors_pick_the_smallest_density_that_covers_the_scale() {
        let set = x_set();
        let pick = |scale| set.select(scale, 0.0);
        assert_eq!(pick(1.0), Some(0));
        assert_eq!(pick(0.5), Some(0), "below 1x: the smallest");
        assert_eq!(pick(1.25), Some(1));
        assert_eq!(pick(1.5), Some(1));
        assert_eq!(pick(2.0), Some(1), "exact match");
        assert_eq!(pick(2.5), Some(2));
        assert_eq!(pick(3.0), Some(2));
        assert_eq!(pick(3.5), Some(2), "above every candidate: the densest");
        assert_eq!(pick(8.0), Some(2));
    }

    #[test]
    fn insertion_order_does_not_matter_and_ties_keep_the_first() {
        let set = ImageSet::new()
            .with_density(3.0, solid(3, 3))
            .with_density(1.0, solid(1, 1))
            .with_density(2.0, solid(2, 2))
            .with_density(2.0, solid(4, 4));
        assert_eq!(set.select(1.0, 0.0), Some(1));
        assert_eq!(set.select(1.5, 0.0), Some(2), "first of the two 2x");
        assert_eq!(set.select(2.5, 0.0), Some(0));
        assert_eq!(set.select(4.0, 0.0), Some(0));
    }

    #[test]
    fn invalid_scales_count_as_one_and_invalid_descriptors_are_dropped() {
        let mut set = x_set();
        for bad in [0.0, -2.0, f32::NAN, f32::INFINITY] {
            assert_eq!(set.select(bad, 0.0), Some(0), "scale {bad}");
        }
        assert!(!set.push(ImageDescriptor::Density(0.0), solid(1, 1)));
        assert!(!set.push(ImageDescriptor::Density(f32::NAN), solid(1, 1)));
        assert!(!set.push(ImageDescriptor::Width(0), solid(1, 1)));
        assert_eq!(set.len(), 3);
        assert_eq!(ImageSet::new().select(2.0, 100.0), None);
        assert!(ImageSet::new().is_empty());
    }

    #[test]
    fn w_descriptors_use_the_slot_width_like_srcset() {
        // A 400 dp slot: 400w = 1x, 800w = 2x, 1200w = 3x.
        let set = ImageSet::new()
            .with_width(1200, solid(12, 1))
            .with_width(400, solid(4, 1))
            .with_width(800, solid(8, 1));
        assert_eq!(set.select(1.0, 400.0), Some(1));
        assert_eq!(set.select(1.25, 400.0), Some(2));
        assert_eq!(set.select(1.5, 400.0), Some(2));
        assert_eq!(set.select(2.0, 400.0), Some(2));
        assert_eq!(set.select(2.5, 400.0), Some(0));
        assert_eq!(set.select(3.5, 400.0), Some(0), "densest");
        // A narrower slot needs fewer pixels: 200 dp at 2x = 400 px.
        assert_eq!(set.select(2.0, 200.0), Some(1));
        // A rounding hair below the scale still counts (960 / 480.0001).
        let tight = ImageSet::new()
            .with_width(960, solid(1, 1))
            .with_width(2000, solid(1, 1));
        assert_eq!(tight.select(2.0, 480.0001), Some(0));
        // No usable slot: `w` candidates are skipped, then the first.
        assert_eq!(set.select(2.0, 0.0), Some(0));
        assert_eq!(set.select(2.0, f32::NAN), Some(0));
        assert_eq!(
            ImageDescriptor::Width(800).effective_density(400.0),
            Some(2.0)
        );
        assert_eq!(ImageDescriptor::Width(800).effective_density(-1.0), None);
    }

    #[test]
    fn mixed_x_and_w_compare_by_effective_density() {
        let set = ImageSet::new()
            .with_density(1.0, solid(1, 1))
            .with_width(600, solid(6, 1)); // 1.5x in a 400 dp slot
        assert_eq!(set.select(1.25, 400.0), Some(1));
        assert_eq!(set.select(1.0, 400.0), Some(0));
        assert_eq!(set.select(2.0, 400.0), Some(1), "densest");
        // Without a slot only the `x` candidate counts.
        assert_eq!(set.select(2.0, 0.0), Some(0));
    }

    fn lay_out(image: &mut Md3Image, scale: f32) -> LayoutRect {
        let mut engine = LayoutEngine::new();
        let ctx = CssContext::new(800.0, 600.0).with_scale_factor(scale);
        let node = image.layout(&mut engine, &ctx);
        assert!(engine.compute_layout(node, 800.0, 600.0).is_ok());
        engine
            .get_layout_rect(node, iron_engine_core::layout::Point::ZERO)
            .unwrap_or_default()
    }

    #[test]
    fn natural_size_is_pixels_over_density() {
        let mut image = Md3Image::with_sources(
            ImageSet::new()
                .with_density(1.0, solid(100, 50))
                .with_density(2.0, solid(200, 100)),
        );
        let r = lay_out(&mut image, 2.0);
        assert_eq!(image.chosen_source(), Some(1));
        assert_eq!(image.source_density(), 2.0);
        assert_eq!((r.width, r.height), (100.0, 50.0), "200 px at 2x = 100 dp");
        let r = lay_out(&mut image, 1.0);
        assert_eq!(image.chosen_source(), Some(0));
        assert_eq!((r.width, r.height), (100.0, 50.0));
        // A lone 2x candidate also lays out at half its pixel size.
        let mut lone = Md3Image::with_sources(ImageSet::new().with_density(2.0, solid(64, 32)));
        let r = lay_out(&mut lone, 1.0);
        assert_eq!((r.width, r.height), (32.0, 16.0));
        // A plain source keeps 1 px = 1 dp.
        let mut plain = Md3Image::new(solid(64, 32));
        let r = lay_out(&mut plain, 3.0);
        assert_eq!((r.width, r.height), (64.0, 32.0));
        // An empty set: no candidate, zero box, no load.
        let mut empty = Md3Image::with_sources(ImageSet::new());
        let r = lay_out(&mut empty, 2.0);
        assert_eq!(empty.chosen_source(), None);
        assert_eq!((r.width, r.height), (0.0, 0.0));
    }

    #[test]
    fn a_scale_change_repicks_once_and_rest_does_no_work() {
        let mut image = Md3Image::with_sources(x_set()).with_size(40.0, 40.0);
        let theme = ThemeManager::default();
        let r = lay_out(&mut image, 1.0);
        iron_engine_core::css::values::set_frame_scale_factor(1.0);
        image.render(r, r, &theme, &mut Vec::new());
        assert_eq!(image.chosen_source(), Some(0));
        let picks = image_source_picks();
        for _ in 0..10 {
            let r = lay_out(&mut image, 1.0);
            image.render(r, r, &theme, &mut Vec::new());
        }
        assert_eq!(image_source_picks(), picks, "no choice at rest");
        // The window moves to a 2.5x monitor: the next layout picks 3x.
        let r = lay_out(&mut image, 2.5);
        assert_eq!(image.chosen_source(), Some(2));
        assert_eq!(image_source_picks(), picks + 1);
        iron_engine_core::css::values::set_frame_scale_factor(2.5);
        image.render(r, r, &theme, &mut Vec::new());
        assert_eq!(
            image_source_picks(),
            picks + 1,
            "paint agrees: no new choice"
        );
        // Paint alone also catches a change (no layout in between).
        iron_engine_core::css::values::set_frame_scale_factor(1.5);
        image.render(r, r, &theme, &mut Vec::new());
        assert_eq!(image.chosen_source(), Some(1));
        assert_eq!(image_source_picks(), picks + 2);
        iron_engine_core::css::values::set_frame_scale_factor(1.0);
    }

    #[cfg(feature = "image-png")]
    #[test]
    fn encoded_sources_read_jpeg_and_webp_sizes_and_decode() {
        let webp: &[u8] = include_bytes!("../../iron-engine-core/tests/data/webp/lossy_alpha.webp");
        let jpeg: &[u8] = include_bytes!("../../iron-engine-core/tests/data/jpeg/baseline_420.jpg");
        assert_eq!(ImageSource::webp(webp).intrinsic_size(), Some((37, 29)));
        assert_eq!(ImageSource::jpeg(jpeg).intrinsic_size(), Some((37, 29)));
        let decoded = iron_engine_core::image::decode_cached(webp).map(|i| (i.width, i.height));
        assert_eq!(decoded, Ok((37, 29)));
    }
}
