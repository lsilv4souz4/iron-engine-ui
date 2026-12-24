//! "Image formats" page: WebP (lossy, lossless and lossy with
//! alpha) and JPEG (baseline and progressive) decoded by the in-house
//! decoders, and the choice of an image by screen density (`ImageSet`,
//! `Md3Image::with_sources`, like HTML `srcset`).
//!
//! The baseline JPEG (`landscape.jpg`, 360 x 240, 4:2:0) was drawn
//! and saved with the Windows encoder (GDI+), so it is a file the engine did
//! not write; the progressive one is the tile texture of the 3D scene page.
//! `landscape_444.jpg` (chroma 4:4:4) and `landscape_gray.jpg` (one
//! component) hold the same picture, written by a small baseline encoder
//! made for these samples (not part of the engine) with the tables of
//! `landscape.jpg`; the Windows decoder reads both.
//!
//! The three WebP files (under 2 KB each) are copies of the conformance
//! fixtures of `crates/iron-engine-core/tests/data/webp/`. The density candidates
//! are generated here. Decoding runs off the UI thread once; at rest the
//! page does no work.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, muted, section};
use iron_engine_ui::design::tokens::shape::ShapeCorner;
use iron_engine_ui::image::encode_png_rgba;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Fit, ImageSet, ImageSource, Md3Image};

const LOSSY_WEBP: &[u8] = include_bytes!("../../../assets/images/webp/lossy_big.webp");
const LOSSY_ALPHA_WEBP: &[u8] = include_bytes!("../../../assets/images/webp/lossy_alpha_big.webp");
const LOSSLESS_WEBP: &[u8] = include_bytes!("../../../assets/images/webp/lossless_rgba.webp");
const BASELINE_JPEG: &[u8] = include_bytes!("../../../assets/images/landscape.jpg");
const BASELINE_444_JPEG: &[u8] = include_bytes!("../../../assets/images/landscape_444.jpg");
const GRAY_JPEG: &[u8] = include_bytes!("../../../assets/images/landscape_gray.jpg");
const PROGRESSIVE_JPEG: &[u8] = crate::demos::media::scene3d_jpeg::TILES_JPEG;

pub const PAGE: Page = Page::new(
    "image_formats",
    build_image_formats_demo,
    GallerySection::Components,
    "Media and icons",
    "Image formats",
    "JPEG and WebP with in-house decoders, SVG as a vector and image choice by density with ImageSet.",
    "let photo = Md3Image::new(ImageSource::webp(bytes)).with_alt(\"Photo\");\nlet sharp = Md3Image::with_sources(\n    ImageSet::new()\n        .with_density(1.0, ImageSource::webp(photo_1x))\n        .with_density(2.0, ImageSource::webp(photo_2x))\n        .with_density(3.0, ImageSource::webp(photo_3x)),\n)\n.with_size(96.0, 64.0);",
);

fn captioned(caption: &str, image: Md3Image) -> FlexContainer {
    let mut col = column(6.0);
    col.style.max_width = CssValue::Percent(100.0);
    col.add_child(crate::demos::common::wide(image).with_label(caption));
    col.add_child(muted(caption, TypeRole::LabelMedium));
    col
}

fn webp_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    row.add_child(captioned(
        tr("Lossy (VP8), 130 × 67 px, 1.6 KB"),
        Md3Image::new(ImageSource::webp(LOSSY_WEBP))
            .with_size(195.0, 100.0)
            .with_fit(Fit::Contain)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr("Yellow circle on a gradient, lossy WebP"))
            .with_preview(true),
    ));
    row.add_child(captioned(
        tr("Lossy with alpha channel (ALPH)"),
        Md3Image::new(ImageSource::webp(LOSSY_ALPHA_WEBP))
            .with_size(195.0, 100.0)
            .with_fit(Fit::Contain)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr("Gradient with wavy transparency, WebP with alpha"))
            .with_preview(true),
    ));
    row.add_child(captioned(
        tr("Lossless (VP8L), 37 × 29 px enlarged"),
        Md3Image::new(ImageSource::webp(LOSSLESS_WEBP))
            .with_size(148.0, 116.0)
            .with_fit(Fit::Fill)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr("Small gradient, lossless WebP")),
    ));
    section(
        "WebP",
        tr("In-house decoder, bit-for-bit identical to libwebp on the test files. Animations show the first frame."),
        row,
    )
}

fn jpeg_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    row.add_child(captioned(
        tr("Baseline, chroma 4:2:0, 360 × 240 px, 9.2 KB"),
        Md3Image::new(ImageSource::jpeg(BASELINE_JPEG))
            .with_size(360.0, 240.0)
            .with_fit(Fit::Contain)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr(
                "Landscape with a sun, mountains and the text Iron JPEG, baseline JPEG",
            ))
            .with_preview(true),
    ));
    row.add_child(captioned(
        tr("Baseline, chroma 4:4:4, 360 × 240 px, 11.6 KB"),
        Md3Image::new(ImageSource::jpeg(BASELINE_444_JPEG))
            .with_size(360.0, 240.0)
            .with_fit(Fit::Contain)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr("The same landscape, baseline JPEG with 4:4:4 chroma"))
            .with_preview(true),
    ));
    row.add_child(captioned(
        tr("Baseline, grayscale, 360 × 240 px, 6.8 KB"),
        Md3Image::new(ImageSource::jpeg(GRAY_JPEG))
            .with_size(360.0, 240.0)
            .with_fit(Fit::Contain)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr("The same landscape, grayscale JPEG"))
            .with_preview(true),
    ));
    row.add_child(captioned(
        tr("Progressive, chroma 4:2:0, 256 × 256 px, 10.8 KB"),
        Md3Image::new(ImageSource::jpeg(PROGRESSIVE_JPEG))
            .with_size(240.0, 240.0)
            .with_fit(Fit::Contain)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr("Tiles, progressive JPEG"))
            .with_preview(true),
    ));
    section(
        "JPEG",
        tr("In-house decoder: baseline and progressive, 4:2:0 and 4:4:4 chroma, grayscale. Checked against libjpeg on the test files. Decoding runs off the UI thread."),
        row,
    )
}

/// `w` × `h` candidate with a checker of `[r, g, b]` and white, encoded as
/// PNG: small PNGs decode inline on the first paint, so the first frame is
/// already final (raw RGBA would premultiply on the executor).
fn candidate(w: u32, h: u32, [r, g, b]: [u8; 3]) -> ImageSource {
    let pixels: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            if (x / 8 + y / 8) % 2 == 0 {
                [r, g, b, 255]
            } else {
                [255, 255, 255, 255]
            }
        })
        .collect();
    match encode_png_rgba(w, h, &pixels) {
        Ok(png) => ImageSource::png(png),
        Err(_) => ImageSource::rgba(w, h, pixels),
    }
}

fn density_section() -> FlexContainer {
    let set = ImageSet::new()
        .with_density(1.0, candidate(96, 64, [0x1E, 0x6E, 0xC8]))
        .with_density(2.0, candidate(192, 128, [0x1E, 0x8C, 0x5A]))
        .with_density(3.0, candidate(288, 192, [0xC2, 0x5E, 0x00]));
    let mut col = column(8.0);
    col.add_child(
        Md3Image::with_sources(set)
            .with_size(96.0, 64.0)
            .with_shape(ShapeCorner::Small)
            .with_alt(tr("Sample chosen by screen density")),
    );
    col.add_child(muted(
        tr("Blue = 1x, green = 2x, orange = 3x. The window picks the lowest density that reaches its scale; when it moves to another monitor, the choice is made again and the previous texture is released."),
        TypeRole::BodySmall,
    ));
    section(
        tr("Image by screen density"),
        tr("ImageSet holds the same image at several resolutions; the 96 × 64 dp square shows the one that matches the scale of this window."),
        col,
    )
}

/// A small static SVG: shapes, a gradient, a reused symbol and a clip.
const ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80">
  <defs>
    <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#6750A4"/><stop offset="1" stop-color="#E8DEF8"/>
    </linearGradient>
    <clipPath id="frame"><rect width="120" height="80" rx="12"/></clipPath>
    <symbol id="star" viewBox="0 0 10 10"><path d="M5 0 6.2 3.8 10 3.8 7 6.2 8 10 5 7.6 2 10 3 6.2 0 3.8 3.8 3.8Z"/></symbol>
  </defs>
  <g clip-path="url(#frame)">
    <rect width="120" height="80" fill="url(#sky)"/>
    <circle cx="92" cy="22" r="10" fill="#FFD54F"/>
    <path d="M0 80 40 38 64 60 84 44 120 80Z" fill="#21005D"/>
    <use href="#star" x="14" y="10" width="10" height="10" fill="#FFFFFF"/>
    <use href="#star" x="34" y="20" width="6" height="6" fill="#FFFFFF"/>
  </g>
</svg>"##;

fn svg_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    for (w, h) in [(120.0, 80.0), (240.0, 160.0)] {
        // A box of the drawing's size: the deferred raster has no width of
        // its own until it is ready.
        let mut slot = FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Dp(w))
                .with_height(CssValue::Dp(h)),
        );
        slot.add_child(crate::demos::media::canvas::canvas_image_over(
            w,
            h,
            tr("Landscape in SVG"),
            iron_engine_ui::render::CanvasColor::rgba(0, 0, 0, 0),
            move |c| {
                if let Ok(doc) = iron_engine_ui::svg::parse_svg(
                    ICON_SVG,
                    &iron_engine_ui::svg::SvgLimits::default(),
                ) {
                    c.replay(&doc.to_scene(w, h));
                }
            },
        ));
        row.add_child(slot);
    }
    section(
        tr("Safe SVG"),
        tr("A static subset of SVG (shapes, paths, gradients, symbol/use, clipPath) becomes a vector scene, with no scripts or external references. The same file at two sizes, without losing sharpness."),
        row,
    )
}

/// Example tab of the page.
pub fn build_image_formats_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(jpeg_section());
    col.add_child(webp_section());
    col.add_child(density_section());
    col.add_child(svg_section());
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_ui::image::{decode, DecodeLimits};

    #[test]
    fn embedded_webp_files_decode() -> Result<(), String> {
        for (bytes, (w, h)) in [
            (LOSSY_WEBP, (130, 67)),
            (LOSSY_ALPHA_WEBP, (130, 67)),
            (LOSSLESS_WEBP, (37, 29)),
        ] {
            let image = decode(bytes, &DecodeLimits::default()).map_err(|e| format!("{e:?}"))?;
            assert_eq!((image.width, image.height), (w, h));
        }
        Ok(())
    }

    #[test]
    fn embedded_jpeg_files_decode() -> Result<(), String> {
        for (bytes, (w, h)) in [
            (BASELINE_JPEG, (360, 240)),
            (BASELINE_444_JPEG, (360, 240)),
            (GRAY_JPEG, (360, 240)),
            (PROGRESSIVE_JPEG, (256, 256)),
        ] {
            let image = decode(bytes, &DecodeLimits::default()).map_err(|e| format!("{e:?}"))?;
            assert_eq!((image.width, image.height), (w, h));
        }
        // The 4:4:4 file shows the colours the Windows decoder reads
        // in it (sky 33, 62, 138; sun 254, 214, 80), and the grayscale file
        // has equal channels at the values Windows reads (62 and 211).
        let near = |got: &[u8], want: [u8; 3]| {
            got.len() >= 3 && got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 3)
        };
        let full =
            decode(BASELINE_444_JPEG, &DecodeLimits::default()).map_err(|e| format!("{e:?}"))?;
        let gray = decode(GRAY_JPEG, &DecodeLimits::default()).map_err(|e| format!("{e:?}"))?;
        let pixel = |image: &iron_engine_ui::image::RgbaImage, x: usize, y: usize| {
            let i = (y * image.width as usize + x) * 4;
            image
                .pixels
                .get(i..i + 3)
                .map(<[u8]>::to_vec)
                .unwrap_or_default()
        };
        assert!(
            near(&pixel(&full, 180, 4), [33, 62, 138]),
            "{:?}",
            pixel(&full, 180, 4)
        );
        assert!(
            near(&pixel(&full, 282, 72), [254, 214, 80]),
            "{:?}",
            pixel(&full, 282, 72)
        );
        assert!(
            near(&pixel(&gray, 180, 4), [62; 3]),
            "{:?}",
            pixel(&gray, 180, 4)
        );
        assert!(
            near(&pixel(&gray, 282, 72), [211; 3]),
            "{:?}",
            pixel(&gray, 282, 72)
        );
        // The baseline file's sky is blue at the top and its sun is yellow:
        // the colour planes came out in the right order.
        let image =
            decode(BASELINE_JPEG, &DecodeLimits::default()).map_err(|e| format!("{e:?}"))?;
        let at = |x: usize, y: usize| {
            let i = (y * image.width as usize + x) * 4;
            image
                .pixels
                .get(i..i + 3)
                .map(<[u8]>::to_vec)
                .unwrap_or_default()
        };
        let sky = at(180, 4);
        assert!(sky.len() == 3 && sky[2] > sky[0] + 40, "sky {sky:?}");
        let sun = at(282, 72);
        assert!(
            sun.len() == 3 && sun[0] > 200 && sun[1] > 170 && sun[2] < 140,
            "sun {sun:?}"
        );
        Ok(())
    }

    #[test]
    fn density_set_picks_by_scale() {
        let set = ImageSet::new()
            .with_density(1.0, candidate(4, 4, [0, 0, 0]))
            .with_density(2.0, candidate(8, 8, [0, 0, 0]))
            .with_density(3.0, candidate(12, 12, [0, 0, 0]));
        assert_eq!(set.select(1.0, 96.0), Some(0));
        assert_eq!(set.select(1.5, 96.0), Some(1));
        assert_eq!(set.select(4.0, 96.0), Some(2));
    }

    #[test]
    fn the_sample_svg_parses_and_draws() -> Result<(), String> {
        let doc =
            iron_engine_ui::svg::parse_svg(ICON_SVG, &iron_engine_ui::svg::SvgLimits::default())
                .map_err(|e| e.to_string())?;
        assert!(!doc.to_scene(120.0, 80.0).is_empty());
        Ok(())
    }
}
