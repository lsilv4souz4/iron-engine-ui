//! "JPEG texture" section of the 3D scene page.
//!
//! A tile texture (made for the gallery, progressive JPEG 256 x 256 with
//! 4:2:0 chroma) is decoded by Iron's own JPEG decoder
//! (`iron_engine_core::image::decode_jpeg`, no crates) and shown in an `Md3Image`.
//! The same texture covers the floor of the glTF model.

use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::image::{decode_jpeg, DecodeLimits};
use iron_engine_ui::widgets::{ImageSource, Md3Image};
use std::sync::Arc;

/// The tile texture, original to the gallery.
pub const TILES_JPEG: &[u8] = include_bytes!("../../../assets/images/scene3d-tiles.jpg");

/// The section: title and the decoded image (or the error).
pub fn section() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(8.0);
    match decode_jpeg(TILES_JPEG, &DecodeLimits::default()) {
        Ok(img) => {
            col.add_child(Label::new(if is_pt() {
                format!(
                    "Textura JPEG progressiva {} × {}, decodificada pelo decodificador próprio do Iron",
                    img.width, img.height
                )
            } else {
                format!(
                    "Progressive JPEG texture {} × {}, decoded by Iron's own decoder",
                    img.width, img.height
                )
            }));
            col.add_child(
                Md3Image::new(ImageSource::Rgba {
                    width: img.width,
                    height: img.height,
                    bytes: Arc::from(img.pixels),
                })
                .with_size(160.0, 160.0)
                .with_alt(tr("Terracotta tiles with light grout")),
            );
        }
        Err(error) => col.add_child(Label::new(if is_pt() {
            format!("JPEG inválido: {error}")
        } else {
            format!("Invalid JPEG: {error}")
        })),
    }
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiles_decode_to_terracotta() -> Result<(), String> {
        let img = decode_jpeg(TILES_JPEG, &DecodeLimits::default()).map_err(|e| e.to_string())?;
        assert_eq!((img.width, img.height), (256, 256));
        // The middle of a tile is reddish orange.
        let at = ((32 * 256 + 32) * 4) as usize;
        let px = img.pixels.get(at..at + 3).unwrap_or(&[0, 0, 0]);
        assert!(px[0] > 150 && px[0] > px[1] + 50 && px[1] > px[2], "{px:?}");
        Ok(())
    }
}
