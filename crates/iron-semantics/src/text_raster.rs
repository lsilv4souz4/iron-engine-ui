//! # Host rasterizer for clusters no font face can draw
//!
//! A browser has no system font database the core can read, so emoji, CJK
//! and other scripts outside the embedded families would shape to `.notdef`
//! (tofu). The browser itself can draw them: its Canvas 2D `fillText` uses the
//! page's own font fallback, including the system color emoji font. A host
//! installs a [`ClusterRasterizer`] that measures and draws one grapheme
//! cluster into an RGBA bitmap; the glyph atlas then uses it as a last-resort
//! face:
//!
//! * a cluster with emoji presentation for which no color face exists;
//! * a cluster no face covers at all (CJK, other scripts).
//!
//! The atlas caches the advance per cluster and size and the bitmap like any
//! other glyph raster (per face, glyph and size). Hosts with system fonts
//! (desktop, mobile) install nothing and keep their behavior unchanged.

use std::sync::{Arc, OnceLock};

/// One grapheme cluster drawn by a [`ClusterRasterizer`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClusterBitmap {
    /// Width of the bitmap, in pixels.
    pub width: u32,
    /// Height of the bitmap, in pixels.
    pub height: u32,
    /// Horizontal offset from the pen position to the bitmap's left edge, in
    /// pixels (negative when the ink starts left of the pen).
    pub left: i32,
    /// Distance from the baseline up to the bitmap's top edge, in pixels.
    pub top: i32,
    /// Straight-alpha (not premultiplied) RGBA8 pixels, row-major,
    /// `width * height * 4` bytes. Monochrome glyphs must be drawn in white:
    /// a bitmap without chroma becomes a coverage mask tinted with the text
    /// color, one with chroma keeps its own colors.
    pub rgba: Vec<u8>,
}

/// Measures and draws grapheme clusters with the host's own text stack.
///
/// Called from the thread that shapes or rasterizes text. Implementations
/// should be cheap to call repeatedly; the atlas caches their results.
pub trait ClusterRasterizer: Send + Sync {
    /// Advance width of `cluster` at `px` pixels per em (`emoji` as in
    /// [`Self::rasterize`]), or `None` when the
    /// host cannot draw it (the atlas then keeps its previous behavior).
    fn advance(&self, cluster: &str, px: f32, emoji: bool) -> Option<f32>;
    /// Draws `cluster` at `px` pixels per em. `emoji` asks for the color
    /// emoji presentation (the host should prefer its emoji font). `None` or an
    /// empty bitmap draws nothing (the advance is still kept).
    fn rasterize(&self, cluster: &str, px: f32, emoji: bool) -> Option<ClusterBitmap>;
}

static RASTERIZER: OnceLock<Arc<dyn ClusterRasterizer>> = OnceLock::new();

/// Installs the process-wide [`ClusterRasterizer`]. Install it before the
/// first text is shaped (font choices are cached per cluster); once set it
/// cannot change and the offered value is returned in `Err`.
pub fn install_cluster_rasterizer(
    rasterizer: Arc<dyn ClusterRasterizer>,
) -> Result<(), Arc<dyn ClusterRasterizer>> {
    RASTERIZER.set(rasterizer)
}

/// The installed [`ClusterRasterizer`], if any.
pub fn cluster_rasterizer() -> Option<Arc<dyn ClusterRasterizer>> {
    RASTERIZER.get().cloned()
}

/// True when some pixel is visibly colored (not a shade of gray): such a
/// bitmap is a color glyph, otherwise its alpha is a coverage mask.
#[doc(hidden)]
pub fn has_chroma(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>().0.iter().any(|p| {
        p[3] > 32
            && (p[0].abs_diff(p[1]) > 24 || p[1].abs_diff(p[2]) > 24 || p[0].abs_diff(p[2]) > 24)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_or_gray_pixels_are_a_mask_colored_ones_are_color() {
        assert!(!has_chroma(&[255, 255, 255, 255, 128, 128, 128, 40]));
        assert!(has_chroma(&[255, 200, 0, 255]));
        // Faint colored fringe below the alpha threshold does not count.
        assert!(!has_chroma(&[255, 0, 0, 10]));
    }

    #[test]
    fn a_color_needs_two_channels_far_apart_on_a_visible_pixel() {
        // Each pair of channels alone: 25 apart, the others closer.
        for pixel in [[100, 125, 112], [112, 100, 125], [100, 112, 125]] {
            let [r, g, b] = pixel;
            assert!(has_chroma(&[r, g, b, 255]), "{pixel:?}");
        }
        // 24 apart is still a shade of gray.
        assert!(!has_chroma(&[100, 124, 112, 255]));
        assert!(!has_chroma(&[112, 100, 124, 255]));
        assert!(!has_chroma(&[100, 112, 124, 255]));
        // Alpha 33 is the faintest that counts.
        assert!(has_chroma(&[255, 0, 0, 33]));
        assert!(!has_chroma(&[255, 0, 0, 32]));
        assert!(!has_chroma(&[]));
    }

    #[test]
    fn the_first_installed_rasterizer_stays() {
        struct Fixed(f32);
        impl ClusterRasterizer for Fixed {
            fn advance(&self, _: &str, _: f32, _: bool) -> Option<f32> {
                Some(self.0)
            }
            fn rasterize(&self, _: &str, _: f32, _: bool) -> Option<ClusterBitmap> {
                None
            }
        }
        // The slot is process-wide; this is the only test that fills it.
        assert!(cluster_rasterizer().is_none());
        assert!(install_cluster_rasterizer(Arc::new(Fixed(3.0))).is_ok());
        let refused = install_cluster_rasterizer(Arc::new(Fixed(9.0))).err();
        let advance = |r: Arc<dyn ClusterRasterizer>| r.advance("x", 16.0, false);
        assert_eq!(refused.and_then(advance), Some(9.0));
        assert_eq!(cluster_rasterizer().and_then(advance), Some(3.0));
    }
}
