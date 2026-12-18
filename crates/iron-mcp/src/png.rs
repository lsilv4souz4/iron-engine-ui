//! Window capture encoding: PNG through the in-house encoder of iron-engine-core
//! (`image-png` feature) and base64 for the MCP blob resource.

/// PNG bytes of an RGBA8 image, or a message.
pub(crate) fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    iron_engine_core::image::encode_png_rgba(width, height, rgba).map_err(|e| format!("{e:?}"))
}

/// Standard base64 with padding.
pub fn base64(data: &[u8]) -> String {
    iron_engine_runtime::common::base64::encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trips_through_the_in_house_decoder() {
        let rgba: Vec<u8> = (0..4 * 3 * 2).map(|i| (i * 7) as u8).collect();
        let png = encode_rgba(3, 2, &rgba).unwrap_or_default();
        let image = iron_engine_core::image::decode_png(&png, &Default::default());
        assert!(image.is_ok_and(|img| img.width == 3 && img.height == 2));
        assert!(encode_rgba(3, 2, &rgba[1..]).is_err());
    }

    #[test]
    fn base64_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
