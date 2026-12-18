//! Categorical and sequential palette.

use super::*;

// ---------------------------------------------------------------- cores

/// Categorical color `i` (the same formula as [`crate::Md3Chart::series_color`]):
/// primary hue rotated by the golden angle, chroma ≥ 48, tone 40/80.
///
/// From [`PALETTE_SIZE`] categories on, the colors repeat (`i` modulo
/// [`PALETTE_SIZE`]): each new color costs an HCT solver run and, with thousands of
/// items (treemap, sankey), solving one per item blows the frame budget.
pub fn palette_color(theme: &ThemeManager, i: usize) -> Argb {
    let i = i % PALETTE_SIZE;
    let s = theme.scheme();
    PALETTE_MEMO.with(|m| {
        let mut m = m.borrow_mut();
        let key = (s.primary.0, s.is_dark);
        if m.key != Some(key) {
            m.key = Some(key);
            m.base = Hct::from_argb(s.primary);
            m.colors.clear();
        }
        if let Some(Some(c)) = m.colors.get(i) {
            return *c;
        }
        let base = m.base;
        let hue = (base.hue() + 137.508 * i as f64).rem_euclid(360.0);
        let chroma = base.chroma().max(48.0);
        let tone = if s.is_dark { 80.0 } else { 40.0 };
        let c = Hct::from_hct(hue, chroma, tone).argb();
        if m.colors.len() <= i {
            m.colors.resize(i + 1, None);
        }
        if let Some(slot) = m.colors.get_mut(i) {
            *slot = Some(c);
        }
        c
    })
}

/// Number of distinct categorical colors of [`palette_color`].
pub const PALETTE_SIZE: usize = 32;

/// Categorical colors already resolved (HCT → ARGB is expensive: one solver per color),
/// per theme (primary and light/dark).
struct PaletteMemo {
    key: Option<(u32, bool)>,
    base: Hct,
    colors: Vec<Option<Argb>>,
}

iron_thread_store::thread_store! {
    static PALETTE_MEMO: RefCell<PaletteMemo> = RefCell::new(PaletteMemo {
        key: None,
        base: Hct::from_argb(Argb(0xFF6750A4)),
        colors: Vec::new(),
    });
}

/// Sequential HCT scale at `t ∈ [0, 1]`: primary hue, tone from 92 to 30 in
/// light (higher values darker) and from 25 to 85 in dark.
///
/// `t` is quantised to [`SEQUENTIAL_STEPS`] steps and each step
/// is solved once per theme (a heatmap solved one HCT colour per cell, on
/// every raster and every label pass). 256 steps are finer than a tone unit.
pub fn sequential_color(theme: &ThemeManager, t: f64) -> Argb {
    sequential_pair(theme, t).0
}

/// Steps of the [`sequential_color`] table.
pub const SEQUENTIAL_STEPS: usize = 256;

/// The sequential colour at `t` and the readable text colour
/// over it ([`on_color`]), both from the per-theme table.
pub(crate) fn sequential_pair(theme: &ThemeManager, t: f64) -> (Argb, Argb) {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let i = (t * (SEQUENTIAL_STEPS - 1) as f64).round() as usize;
    let s = theme.scheme();
    SEQUENTIAL_MEMO.with(|m| {
        let mut m = m.borrow_mut();
        let key = (s.primary.0, s.is_dark);
        if m.key != Some(key) {
            m.key = Some(key);
            m.base = Hct::from_argb(s.primary);
            m.colors = vec![None; SEQUENTIAL_STEPS];
        }
        if let Some(Some(c)) = m.colors.get(i) {
            return *c;
        }
        let base = m.base;
        let t = i as f64 / (SEQUENTIAL_STEPS - 1) as f64;
        let chroma = base.chroma().max(40.0) * (0.35 + 0.65 * t);
        let tone = if s.is_dark {
            25.0 + 60.0 * t
        } else {
            92.0 - 62.0 * t
        };
        let fill = Hct::from_hct(base.hue(), chroma, tone).argb();
        let pair = (fill, on_color(fill));
        if let Some(slot) = m.colors.get_mut(i) {
            *slot = Some(pair);
        }
        pair
    })
}

/// Sequential colours already resolved: (primary, dark) → (fill, text) per
/// step, solved on first use.
struct SequentialMemo {
    key: Option<(u32, bool)>,
    base: Hct,
    colors: Vec<Option<(Argb, Argb)>>,
}

iron_thread_store::thread_store! {
    static SEQUENTIAL_MEMO: RefCell<SequentialMemo> = RefCell::new(SequentialMemo {
        key: None,
        base: Hct::from_argb(Argb(0xFF6750A4)),
        colors: Vec::new(),
    });
}

/// Readable text color over `fill` (near black or near white by tone).
///
/// The two text colours are solved once (the labels of a
/// treemap or funnel solved them per label and per paint).
pub fn on_color(fill: Argb) -> Argb {
    static INKS: std::sync::OnceLock<(Argb, Argb)> = std::sync::OnceLock::new();
    let (dark, light) = *INKS.get_or_init(|| {
        (
            Hct::from_hct(0.0, 0.0, 10.0).argb(),
            Hct::from_hct(0.0, 0.0, 98.0).argb(),
        )
    });
    if Hct::from_argb(fill).tone() >= 60.0 {
        dark
    } else {
        light
    }
}
