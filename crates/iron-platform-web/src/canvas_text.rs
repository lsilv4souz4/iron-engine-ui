//! Emoji and scripts without an embedded face, drawn by the browser.
//!
//! The page has no font database the engine can read, but its Canvas 2D
//! `fillText` uses the browser's own fallback (the system color emoji font,
//! CJK fonts, ...). [`CanvasClusterRasterizer`] measures a grapheme cluster
//! with `measureText` and draws it into a small reusable `<canvas>` (never
//! attached to the page), returning its RGBA pixels; the engine's glyph atlas
//! caches both per cluster and size, so each cluster is drawn once per size.

/// Pixel box of a cluster from `measureText`'s actual bounding box, with one
/// pixel of margin for antialiasing: `(left, top, width, height)` where `left`
/// is the offset from the pen and `top` the distance from the baseline up.
/// `None` for an empty or absurd box (no ink, or larger than 1024 px).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn ink_box(
    left: f64,
    right: f64,
    ascent: f64,
    descent: f64,
) -> Option<(i32, i32, u32, u32)> {
    let finite = [left, right, ascent, descent].iter().all(|v| v.is_finite());
    if !finite || left + right <= 0.0 || ascent + descent <= 0.0 {
        return None;
    }
    let x0 = (-left).floor() as i64 - 1;
    let x1 = right.ceil() as i64 + 1;
    let top = ascent.ceil() as i64 + 1;
    let bottom = descent.ceil() as i64 + 1;
    let (width, height) = (x1 - x0, top + bottom);
    if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
        return None;
    }
    Some((x0 as i32, top as i32, width as u32, height as u32))
}

/// CSS font for a cluster: the platforms' color emoji fonts first when the
/// emoji presentation is wanted, else the browser's default sans-serif chain
/// (which still falls back to an emoji font for pictographs).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn css_font(px: f32, emoji: bool) -> String {
    if emoji {
        format!(
            "{px}px \"Apple Color Emoji\",\"Segoe UI Emoji\",\"Noto Color Emoji\",\"Twemoji Mozilla\",sans-serif"
        )
    } else {
        format!("{px}px sans-serif")
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::{css_font, ink_box};
    use iron_semantics::text_raster::{ClusterBitmap, ClusterRasterizer};
    use std::cell::RefCell;
    use wasm_bindgen::JsCast;
    use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

    /// [`ClusterRasterizer`] over the browser's Canvas 2D text. Install it with
    /// `iron_semantics::text_raster::install_cluster_rasterizer` (iron-host-web does).
    #[derive(Debug, Clone, Copy, Default)]
    pub struct CanvasClusterRasterizer;

    iron_thread_store::thread_store! {
        /// The scratch canvas, created on first use (`None` inside: no 2D
        /// context available, then nothing is drawn).
        static CANVAS: RefCell<Option<Option<(HtmlCanvasElement, CanvasRenderingContext2d)>>> =
            const { RefCell::new(None) };
    }

    fn create() -> Option<(HtmlCanvasElement, CanvasRenderingContext2d)> {
        let document = web_sys::window()?.document()?;
        let canvas: HtmlCanvasElement = document.create_element("canvas").ok()?.dyn_into().ok()?;
        canvas.set_width(64);
        canvas.set_height(64);
        let options = web_sys::ContextAttributes2d::new();
        options.set_will_read_frequently(true);
        let context: CanvasRenderingContext2d = canvas
            .get_context_with_context_options("2d", &options)
            .ok()??
            .dyn_into()
            .ok()?;
        Some((canvas, context))
    }

    fn with_canvas<R>(
        f: impl FnOnce(&HtmlCanvasElement, &CanvasRenderingContext2d) -> Option<R>,
    ) -> Option<R> {
        CANVAS.with(|slot| {
            let mut slot = slot.borrow_mut();
            let pair = slot.get_or_insert_with(create).as_ref()?;
            f(&pair.0, &pair.1)
        })
    }

    impl ClusterRasterizer for CanvasClusterRasterizer {
        fn advance(&self, cluster: &str, px: f32, emoji: bool) -> Option<f32> {
            if !(px.is_finite() && px > 0.0) {
                return None;
            }
            with_canvas(|_, context| {
                context.set_font(&css_font(px, emoji));
                let width = context.measure_text(cluster).ok()?.width();
                width.is_finite().then_some(width as f32)
            })
        }

        fn rasterize(&self, cluster: &str, px: f32, emoji: bool) -> Option<ClusterBitmap> {
            if !(px.is_finite() && px > 0.0) {
                return None;
            }
            with_canvas(|canvas, context| {
                let font = css_font(px, emoji);
                context.set_font(&font);
                let m = context.measure_text(cluster).ok()?;
                let (left, top, width, height) = ink_box(
                    m.actual_bounding_box_left(),
                    m.actual_bounding_box_right(),
                    m.actual_bounding_box_ascent(),
                    m.actual_bounding_box_descent(),
                )?;
                if canvas.width() < width || canvas.height() < height {
                    // Resizing resets the context state: set the font again.
                    canvas.set_width(canvas.width().max(width));
                    canvas.set_height(canvas.height().max(height));
                    context.set_font(&font);
                }
                let (w, h) = (f64::from(width), f64::from(height));
                context.clear_rect(0.0, 0.0, w, h);
                context.set_text_baseline("alphabetic");
                // White: monochrome glyphs become a mask the engine tints.
                context.set_fill_style_str("#ffffff");
                context
                    .fill_text(cluster, f64::from(-left), f64::from(top))
                    .ok()?;
                // getImageData is straight (not premultiplied) RGBA8.
                let data = context.get_image_data(0.0, 0.0, w, h).ok()?;
                Some(ClusterBitmap {
                    width,
                    height,
                    left,
                    top,
                    rgba: data.data().0,
                })
            })
        }
    }
}
#[cfg(target_arch = "wasm32")]
pub use browser::CanvasClusterRasterizer;

#[cfg(test)]
mod tests {
    use super::{css_font, ink_box};

    #[test]
    fn ink_box_adds_a_pixel_of_margin_around_the_ink() {
        // 20 px emoji whose ink starts 0.5 px left of the pen.
        assert_eq!(ink_box(0.5, 19.2, 15.1, 3.9), Some((-2, 17, 23, 22)));
        // Ink entirely right of the pen (negative left extent).
        assert_eq!(ink_box(-2.0, 10.0, 8.0, 0.0), Some((1, 9, 10, 10)));
    }

    #[test]
    fn empty_or_absurd_boxes_draw_nothing() {
        assert_eq!(ink_box(0.0, 0.0, 10.0, 2.0), None);
        assert_eq!(ink_box(0.0, 10.0, 0.0, 0.0), None);
        assert_eq!(ink_box(f64::NAN, 10.0, 8.0, 2.0), None);
        assert_eq!(ink_box(0.0, 5000.0, 8.0, 2.0), None);
    }

    #[test]
    fn emoji_prefer_the_color_emoji_fonts() {
        assert!(css_font(20.0, true).starts_with("20px \"Apple Color Emoji\""));
        assert_eq!(css_font(13.5, false), "13.5px sans-serif");
    }
}
