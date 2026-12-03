//! Plot surface, rasterized on the CPU (texture) or recorded as a
//! vector scene for the GPU ([`PaintCommand::Vector`]).
//!
//! The chart drawing remains the same code over [`Canvas2D`]: with the
//! [`CanvasBackend::Gpu`] backend the canvas is in recording mode and the
//! result is a [`VectorHandle`] (same id across recordings, so the GPU
//! reuses the buffers); with [`CanvasBackend::Cpu`] it is the usual
//! texture (and the raster cache only exists on that path). The screen commands
//! have the same shape in both: area, clip, `uv` and opacity.
//!
//! On the CPU backend the rasterization is a job of the conductor's
//! compute executor ([`SurfaceSlot::start`]) whenever the widget has a host
//! to wake it ([`Wake`]): the paint keeps showing the surface it has, the
//! worker draws on a canvas of its own and the UI thread only uploads the
//! pixels ([`SurfaceSlot::adopt`]). Without a host (a tree painted on its
//! own, as unit tests do) and on the GPU backend (the recording is the scene itself) the
//! drawing is done in place, as before.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use md3_design::ThemeManager;

use iron_engine_core::core::conductor::{spawn_with_token, Reply, TaskScope, Traits};

use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::canvas::{Canvas2D, CanvasStats};
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::scene::{CanvasBackend, TextureHandle, VectorHandle};

use crate::chart::RasterInfo;

/// Largest raster of a plot layer, in pixels.
const MAX_RASTER_PIXELS: f32 = 4_000_000.0;

/// The raster scale of a plot of `plot` dp: at least the window
/// scale factor (so HiDPI stays sharp) and the chart's own 2×, capped
/// at [`MAX_RASTER_PIXELS`]. One function for both widgets.
pub(crate) fn raster_scale(plot: LayoutRect) -> f32 {
    let area = (plot.width * plot.height).max(1.0);
    let max = (MAX_RASTER_PIXELS / area).sqrt();
    crate::chart::RASTER_SCALE
        .max(iron_engine_core::css::values::frame_scale_factor())
        .min(max)
        .max(0.25)
}

/// The part of a raster key that names the theme. The theme's
/// revision changes whenever any resolved colour may have changed, so a
/// layer drawn with a role outside a hand-picked list can no longer be kept
/// across a theme change (the key hashed four colours; kinds draw with
/// others).
pub(crate) fn theme_key(theme: &ThemeManager) -> u64 {
    theme.revision()
}

/// The theme a rasterization job reads, one copy per theme
/// revision. One type for both widgets; compared by revision (two
/// managers share one only when one is an unchanged clone of the other).
#[derive(Debug, Default)]
pub(crate) struct JobTheme(RefCell<Option<Arc<ThemeManager>>>);

impl JobTheme {
    pub(crate) fn get(&self, theme: &ThemeManager) -> Arc<ThemeManager> {
        let mut kept = self.0.borrow_mut();
        if let Some(t) = kept.as_ref() {
            if t.revision() == theme.revision() {
                return Arc::clone(t);
            }
        }
        let t = Arc::new(theme.clone());
        *kept = Some(Arc::clone(&t));
        t
    }
}

/// Where a legend entry goes: its line (from the top of the
/// legend), its start from the left of the legend and its width (dp).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LegendSlot {
    pub line: usize,
    pub x: f32,
    pub width: f32,
}

/// The legend's entries by line, and the "+N" entry for what did
/// not fit.
#[derive(Debug, Default)]
pub(crate) struct LegendLayout {
    pub items: Vec<(LegendSlot, usize)>,
    pub more: Option<(LegendSlot, usize)>,
    pub lines: usize,
}

/// Space between two legend entries (dp).
const LEGEND_GAP: f32 = 16.0;

/// Lays out `count` legend entries of `item_width(i)` dp in lines
/// of `avail` dp, at most `max_lines` of them. What does not fit becomes
/// one last entry of `more_width(rest)` dp on the last line ("+N"). Only
/// the entries placed are measured, so a pie of 5,000 slices measures a
/// line's worth; the legend had one entry per slice on one line.
pub(crate) fn legend_layout(
    count: usize,
    item_width: impl Fn(usize) -> f32,
    more_width: impl Fn(usize) -> f32,
    avail: f32,
    max_lines: usize,
) -> LegendLayout {
    let max_lines = max_lines.max(1);
    let mut out = LegendLayout::default();
    let (mut line, mut x) = (0usize, 0.0f32);
    for i in 0..count {
        let w = item_width(i);
        if x > 0.0 && x + w > avail {
            line += 1;
            x = 0.0;
        }
        if line >= max_lines {
            let last = max_lines - 1;
            let mut rest = count - i;
            loop {
                let end = out
                    .items
                    .last()
                    .filter(|(s, _)| s.line == last)
                    .map_or(0.0, |(s, _)| s.x + s.width + LEGEND_GAP);
                let mw = more_width(rest);
                let on_last = out.items.last().is_some_and(|(s, _)| s.line == last);
                if end + mw <= avail || !on_last {
                    out.more = Some((
                        LegendSlot {
                            line: last,
                            x: end,
                            width: mw,
                        },
                        rest,
                    ));
                    break;
                }
                out.items.pop();
                rest += 1;
            }
            out.lines = max_lines;
            return out;
        }
        out.items.push((LegendSlot { line, x, width: w }, i));
        x += w + LEGEND_GAP;
    }
    out.lines = if count == 0 { 0 } else { line + 1 };
    out
}

#[cfg(test)]
mod legend_tests {
    use super::legend_layout;

    /// Entries wrap into lines; what does not fit in the last line
    /// is one "+N" entry, and only the placed entries are measured.
    #[test]
    fn a_legend_wraps_and_sums_up_what_does_not_fit() {
        let measured = std::cell::Cell::new(0usize);
        let l = legend_layout(
            5000,
            |_| {
                measured.set(measured.get() + 1);
                40.0
            },
            |_| 30.0,
            200.0,
            3,
        );
        assert_eq!(l.lines, 3);
        // 200 dp holds 4 entries of 40 + 16 gaps (4 · 56 − 16 = 208 > 200: 3 + ...).
        let per_line = l.items.iter().filter(|(s, _)| s.line == 0).count();
        assert!(per_line >= 3);
        let (more, rest) = l.more.unwrap_or_default_more();
        assert_eq!(more.line, 2);
        assert!(more.x + more.width <= 200.0);
        assert_eq!(l.items.len() + rest, 5000);
        assert!(measured.get() < 20, "measured {}", measured.get());
        // Few entries: one line, nothing summed up.
        let l = legend_layout(2, |_| 40.0, |_| 30.0, 200.0, 3);
        assert_eq!((l.lines, l.items.len(), l.more.is_none()), (1, 2, true));
    }

    trait OrMore {
        fn unwrap_or_default_more(self) -> (super::LegendSlot, usize);
    }
    impl OrMore for Option<(super::LegendSlot, usize)> {
        fn unwrap_or_default_more(self) -> (super::LegendSlot, usize) {
            self.unwrap_or((
                super::LegendSlot {
                    line: usize::MAX,
                    x: 0.0,
                    width: 0.0,
                },
                0,
            ))
        }
    }
}

/// The layer [`SurfaceSlot::produce`] is asked for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LayerSpec {
    pub key: u64,
    pub backend: CanvasBackend,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

/// What the plot produced.
#[derive(Debug, Clone)]
pub(crate) enum PlotSurface {
    Texture(TextureHandle),
    Vector(VectorHandle),
}

impl PlotSurface {
    /// The whole surface at `rect`, clipped by `clip`.
    pub(crate) fn paint_command(&self, rect: LayoutRect, clip: LayoutRect) -> Option<PaintCommand> {
        match self {
            Self::Texture(t) => Canvas2D::paint_command(*t, rect, clip),
            Self::Vector(v) => v.paint_command(rect, clip),
        }
    }

    /// The `uv` part at `rect` with `opacity` (see
    /// [`Canvas2D::paint_command_uv`]).
    pub(crate) fn paint_command_uv(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        uv: [f32; 4],
        opacity: f32,
    ) -> Option<PaintCommand> {
        match self {
            Self::Texture(t) => Canvas2D::paint_command_uv(*t, rect, clip, uv, opacity),
            Self::Vector(v) => v.paint_command_uv(rect, clip, uv, opacity),
        }
    }
}

/// Host wakeup of the widget that owns the slot.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// The drawing of a layer, callable on the worker or in place.
pub(crate) type Draw = Arc<dyn Fn(&mut Canvas2D) -> usize + Send + Sync>;

/// The widget's wakeup (Debug without printing the closure).
#[derive(Clone, Default)]
pub(crate) struct WakeCell(pub Option<Wake>);

impl WakeCell {
    /// The way to wake the widget's host: the notifier the host bound to the
    /// widget or, before the host binds it (it does so after the first frame
    /// of a new subtree), the UI thread's mailbox of the host in which the
    /// widget is being painted: a posted job makes the host tick its widgets,
    /// and the tick finds the finished rasterization. `None` outside a host.
    pub(crate) fn host(&self) -> Option<Wake> {
        if let Some(wake) = &self.0 {
            return Some(Arc::clone(wake));
        }
        let main = iron_engine_core::core::conductor::current_main_handle()?;
        Some(Arc::new(move || {
            let _ = main.post(|ctx| ctx.request_redraw());
        }))
    }
}

impl std::fmt::Debug for WakeCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Wake(set)"
        } else {
            "Wake(none)"
        })
    }
}

/// What the worker hands back.
struct Drawn {
    canvas: Canvas2D,
    value: usize,
    micros: u64,
}

/// A rasterization running on the compute executor.
struct Pending {
    key: u64,
    reply: Reply<Drawn>,
    /// Set by the worker when the job is over (before the wake).
    done: Arc<AtomicBool>,
    /// The owner was already told that it ended.
    noticed: bool,
    /// Dropping it skips a job that has not started.
    _scope: TaskScope,
}

/// Result of [`SurfaceSlot::adopt`].
pub(crate) enum Adopted {
    /// Nothing finished since the last call.
    Nothing,
    /// The layer of `key` is now the kept surface.
    Done {
        key: u64,
        rendered: Rendered<usize>,
        micros: u64,
    },
    /// The job of `key` did not produce pixels (it panicked or the texture
    /// was refused): the caller draws that key in place.
    Failed(u64),
}

/// Where a layer of the plot is kept between frames.
#[derive(Default)]
pub(crate) struct SurfaceSlot {
    texture: Option<TextureHandle>,
    vector: Option<VectorHandle>,
    pending: Option<Pending>,
}

impl std::fmt::Debug for SurfaceSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceSlot")
            .field("texture", &self.texture)
            .field("vector", &self.vector)
            .field("pending", &self.pending.as_ref().map(|p| p.key))
            .finish()
    }
}

/// Process-wide count of plot rasterizations handed to the compute executor
/// (diagnostics and tests).
static OFFLOADED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many plot rasterizations went to the conductor's compute executor in
/// this process.
pub fn rasters_offloaded() -> u64 {
    OFFLOADED.load(Ordering::Relaxed)
}

/// Result of [`SurfaceSlot::render`].
pub(crate) struct Rendered<R> {
    pub surface: PlotSurface,
    pub value: R,
    pub stats: CanvasStats,
    pub size_px: (u32, u32),
}

impl SurfaceSlot {
    /// The surface kept for `backend`, if it is still valid.
    pub(crate) fn cached(&self, backend: CanvasBackend) -> Option<PlotSurface> {
        match backend {
            CanvasBackend::Cpu => self
                .texture
                .filter(TextureHandle::is_live)
                .map(PlotSurface::Texture),
            CanvasBackend::Gpu => self.vector.clone().map(PlotSurface::Vector),
        }
    }

    /// Draws with `draw` on a canvas of `width` × `height` dp (scale
    /// `scale`) of the `backend` and keeps the result. The other backend is dropped.
    pub(crate) fn render<R>(
        &mut self,
        backend: CanvasBackend,
        width: f32,
        height: f32,
        scale: f32,
        draw: impl FnOnce(&mut Canvas2D) -> R,
    ) -> Option<Rendered<R>> {
        match backend {
            CanvasBackend::Cpu => {
                self.vector = None;
                let mut canvas = Canvas2D::new(width, height, scale);
                let value = draw(&mut canvas);
                let stats = canvas.stats();
                let size_px = canvas.size_px();
                let texture = canvas.upload_owned(&mut self.texture).ok()?;
                Some(Rendered {
                    surface: PlotSurface::Texture(texture),
                    value,
                    stats,
                    size_px,
                })
            }
            CanvasBackend::Gpu => {
                // A CPU rasterization still running is not
                // needed any more; it stayed pending for good (the GPU path
                // never adopts), so the plot reported itself rasterizing.
                self.pending = None;
                if let Some(t) = self.texture.take() {
                    t.release();
                }
                let mut canvas = match &self.vector {
                    Some(prev) => Canvas2D::recording_next(prev.scene(), width, height, scale),
                    None => Canvas2D::recording(width, height, scale),
                };
                let value = draw(&mut canvas);
                let stats = canvas.stats();
                let size_px = canvas.size_px();
                let handle = canvas.finish_recording()?.into_handle();
                self.vector = Some(handle.clone());
                Some(Rendered {
                    surface: PlotSurface::Vector(handle),
                    value,
                    stats,
                    size_px,
                })
            }
        }
    }

    /// The key being drawn on the compute executor, if any.
    pub(crate) fn pending_key(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.key)
    }

    /// A background rasterization ended and waits for
    /// [`SurfaceSlot::adopt`].
    pub(crate) fn finished(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.done.load(Ordering::Acquire))
    }

    /// `true` once per finished background rasterization: the owner
    /// marks itself for repaint (the paint then adopts it). A widget that is
    /// not painted (out of sight) is told once and asks for nothing more.
    pub(crate) fn notice_finished(&mut self) -> bool {
        match &mut self.pending {
            Some(p) if !p.noticed && p.done.load(Ordering::Acquire) => {
                p.noticed = true;
                true
            }
            _ => false,
        }
    }

    /// Starts drawing the layer `key` on the conductor's compute
    /// executor; `wake` runs when it is over. `false` when the executor
    /// refused the job (the caller draws in place). One job per slot: the
    /// caller checks [`SurfaceSlot::pending_key`] first.
    pub(crate) fn start(
        &mut self,
        key: u64,
        width: f32,
        height: f32,
        scale: f32,
        wake: Wake,
        draw: Draw,
    ) -> bool {
        let done = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&done);
        let scope = TaskScope::new();
        let spawned = spawn_with_token(
            Traits::compute().user_visible(),
            scope.token(),
            move || {
                let start = iron_engine_core::time::Instant::now();
                let mut canvas = Canvas2D::new(width, height, scale);
                let value = draw(&mut canvas);
                Drawn {
                    canvas,
                    value,
                    micros: start.elapsed().as_micros() as u64,
                }
            },
            move || {
                flag.store(true, Ordering::Release);
                wake();
            },
        );
        match spawned {
            Ok(reply) => {
                OFFLOADED.fetch_add(1, Ordering::Relaxed);
                self.pending = Some(Pending {
                    key,
                    reply,
                    done,
                    noticed: false,
                    _scope: scope,
                });
                true
            }
            Err(_) => false,
        }
    }

    /// Takes a finished background rasterization and uploads its
    /// pixels (UI thread).
    pub(crate) fn adopt(&mut self) -> Adopted {
        if !self.finished() {
            return Adopted::Nothing;
        }
        let Some(pending) = self.pending.take() else {
            return Adopted::Nothing;
        };
        let key = pending.key;
        let Some(Ok(drawn)) = pending.reply.try_take() else {
            return Adopted::Failed(key);
        };
        self.vector = None;
        let stats = drawn.canvas.stats();
        let size_px = drawn.canvas.size_px();
        match drawn.canvas.upload_owned(&mut self.texture) {
            Ok(texture) => Adopted::Done {
                key,
                rendered: Rendered {
                    surface: PlotSurface::Texture(texture),
                    value: drawn.value,
                    stats,
                    size_px,
                },
                micros: drawn.micros,
            },
            Err(_) => Adopted::Failed(key),
        }
    }

    /// The one raster flow of every plot layer (it was written
    /// twice, in `Md3Chart` and `Md3Plot`). The surface kept for
    /// `layer.key`; otherwise, on the CPU with a host to wake (`wake`), the
    /// drawing goes to the compute executor (`job` builds it) and this
    /// paint shows the surface it has; without a host, on the GPU, or when
    /// the executor refuses or fails, `in_place` draws it now. `kept` is
    /// the key of the kept surface; `drawn` hears of each drawing that
    /// ended.
    pub(crate) fn produce(
        &mut self,
        kept: &mut u64,
        layer: LayerSpec,
        wake: &WakeCell,
        drawn: &mut dyn FnMut(RasterInfo),
        job: impl FnOnce() -> Draw,
        in_place: impl FnOnce(&mut Canvas2D) -> usize,
    ) -> Option<PlotSurface> {
        let LayerSpec {
            key,
            backend,
            width,
            height,
            scale,
        } = layer;
        if *kept == key {
            if let Some(surface) = self.cached(backend) {
                return Some(surface);
            }
        }
        let wake = match backend {
            CanvasBackend::Cpu => wake.host(),
            CanvasBackend::Gpu => None,
        };
        if let Some(wake) = wake {
            let mut now = false;
            match self.adopt() {
                Adopted::Done {
                    key: done_key,
                    rendered,
                    micros,
                } => {
                    *kept = done_key;
                    drawn(RasterInfo {
                        micros,
                        points: rendered.value,
                        segments: rendered.stats.segments,
                        size_px: rendered.size_px,
                    });
                    if done_key == key {
                        return Some(rendered.surface);
                    }
                }
                Adopted::Failed(failed) => now = failed == key,
                Adopted::Nothing => {}
            }
            if !now && self.pending_key().is_none() {
                now = !self.start(key, width, height, scale, wake, job());
            }
            if !now {
                return self.cached(backend);
            }
        }
        let start = iron_engine_core::time::Instant::now();
        // The same drawing, rasterized (CPU) or recorded (GPU).
        let done = self.render(backend, width, height, scale, in_place)?;
        *kept = key;
        drawn(RasterInfo {
            micros: start.elapsed().as_micros() as u64,
            points: done.value,
            segments: done.stats.segments,
            size_px: done.size_px,
        });
        Some(done.surface)
    }

    /// Solta a textura e a cena.
    pub(crate) fn release(&mut self) {
        self.pending = None;
        if let Some(t) = self.texture.take() {
            t.release();
        }
        self.vector = None;
    }
}
