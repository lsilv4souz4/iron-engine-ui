//! Text encoding of byte values for `localStorage`, which only stores
//! UTF-16 strings. Portable and tested on every target.
//!
//! Valid UTF-8 is stored as `u:<text>` (readable in the browser's storage
//! inspector, which matters for the workspace JSON); anything else as
//! `b:<base64>`.

/// Encodes `bytes` as a storage string.
pub fn encode_value(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => format!("u:{text}"),
        Err(_) => format!("b:{}", base64_encode(bytes)),
    }
}

/// Decodes a string produced by [`encode_value`]. `None` for anything else
/// (a value written by another application or a corrupted one).
pub fn decode_value(stored: &str) -> Option<Vec<u8>> {
    if let Some(text) = stored.strip_prefix("u:") {
        Some(text.as_bytes().to_vec())
    } else {
        stored.strip_prefix("b:").and_then(base64_decode)
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    iron_engine_runtime::common::base64::encode(bytes)
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    iron_engine_runtime::common::base64::decode(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_stored_readable_and_binary_as_base64() {
        assert_eq!(encode_value(b"{\"a\":1}"), "u:{\"a\":1}");
        assert_eq!(decode_value("u:{\"a\":1}"), Some(b"{\"a\":1}".to_vec()));
        for bytes in [
            &[][..],
            &[0xff][..],
            &[0xff, 0xfe][..],
            &[0, 1, 2, 0xff][..],
            &[0xc3, 0x28, 0xa0, 0xa1, 9][..],
        ] {
            let stored = encode_value(bytes);
            if std::str::from_utf8(bytes).is_err() {
                assert!(stored.starts_with("b:"), "{stored}");
            }
            assert_eq!(decode_value(&stored).as_deref(), Some(bytes));
        }
    }

    #[test]
    fn base64_matches_the_rfc_vectors_and_rejects_garbage() {
        for (plain, coded) in [
            (&b"f"[..], "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
        ] {
            assert_eq!(base64_encode(plain), coded);
            assert_eq!(base64_decode(coded).as_deref(), Some(plain));
        }
        assert_eq!(decode_value("x:abc"), None);
        assert_eq!(decode_value("b:abc"), None);
        assert_eq!(decode_value("b:Zm9!"), None);
        assert_eq!(decode_value(""), None);
    }

    #[test]
    fn base64_rejects_inner_padding_and_non_canonical_trailing_bits() {
        // Padding inside a non-final quad.
        assert_eq!(decode_value("b:Zg==Zm9v"), None);
        assert_eq!(decode_value("b:Zm8=Zm9v"), None);
        // "Zh==" and "Zm9=" carry non-zero bits that padding discards.
        assert_eq!(decode_value("b:Zh=="), None);
        assert_eq!(decode_value("b:Zm9="), None);
        // The canonical forms still decode.
        assert_eq!(decode_value("b:Zg=="), Some(b"f".to_vec()));
        assert_eq!(decode_value("b:Zm8="), Some(b"fo".to_vec()));
        // Everything the encoder emits round-trips under the stricter rules.
        for len in 0..40u8 {
            let bytes: Vec<u8> = (0..len).map(|i| i.wrapping_mul(37) | 0x80).collect();
            let stored = format!("b:{}", base64_encode(&bytes));
            assert_eq!(decode_value(&stored), Some(bytes));
        }
    }
}
