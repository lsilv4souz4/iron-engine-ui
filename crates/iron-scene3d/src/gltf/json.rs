//! Reading the JSON of glTF files: no serde. The value is the workspace's
//! own document-order [`JsonValue`] and the reader the shared strict one
//! (`iron_engine_runtime::common::json`), with size and depth limits so a
//! hostile file cannot exhaust memory or the stack; numbers are `f64` (glTF
//! needs nothing wider).
//!
//! glTF keeps no JSON type of its own: the few readings the loader needs
//! beyond [`JsonValue`]'s (an index, an `f32`, a fixed-size vector) are the
//! private [`GltfValue`] trait.

use iron_engine_runtime::common::json::{
    parse_with, DuplicateKeys, JsonParseError, JsonValue, ParseOptions,
};

const MAX_DEPTH: usize = 128;

/// The readings of a value the loader needs beyond [`JsonValue`]'s own.
pub(super) trait GltfValue {
    /// The number as a non-negative integer index or count.
    fn as_usize(&self) -> Option<usize>;
    /// The number as `f32`.
    fn as_f32(&self) -> Option<f32>;
    /// The array items (empty for anything else).
    fn items(&self) -> &[JsonValue];
    /// `N` numbers of an array, as `f32`.
    fn f32s<const N: usize>(&self) -> Option<[f32; N]>;
}

impl GltfValue for JsonValue {
    fn as_usize(&self) -> Option<usize> {
        let n = self.as_f64()?;
        (n >= 0.0 && n.fract() == 0.0 && n <= usize::MAX as f64).then_some(n as usize)
    }

    fn as_f32(&self) -> Option<f32> {
        self.as_f64().map(|n| n as f32)
    }

    fn items(&self) -> &[JsonValue] {
        self.as_array().unwrap_or(&[])
    }

    fn f32s<const N: usize>(&self) -> Option<[f32; N]> {
        let items = self.items();
        if items.len() != N {
            return None;
        }
        let mut out = [0.0; N];
        for (o, v) in out.iter_mut().zip(items) {
            *o = v.as_f32()?;
        }
        Some(out)
    }
}

/// Parses a JSON document with the shared strict reader
/// (`iron_engine_runtime::common::json`).
///
/// A repeated member name is allowed and the last value wins, as `JSON.parse`
/// does: RFC 8259 only says names SHOULD be unique, glTF 2.0 adds no rule of
/// its own, and other viewers load such files, so refusing them here would
/// make a model that works elsewhere fail. The text is limited to
/// [`MAX_JSON_INPUT`](super::MAX_JSON_INPUT) bytes and [`MAX_DEPTH`] levels.
pub(super) fn parse(text: &str) -> Result<JsonValue, JsonParseError> {
    let options = ParseOptions::new()
        .max_input(super::MAX_JSON_INPUT)
        .max_depth(MAX_DEPTH)
        .duplicate_keys(DuplicateKeys::LastWins);
    parse_with(text, &options)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    /// About 1 MiB of objects, numbers and strings with escapes.
    fn bench_document() -> String {
        let mut out = String::from("[");
        let mut i = 0;
        while out.len() < 1_000_000 {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"id\":{i},\"name\":\"item \\\"{i}\\\"\\n\\u00e9\\ud83d\\ude00 tab\\t\",\"x\":{}.25,\"y\":-{}e-3,\"on\":true,\"none\":null,\"tags\":[\"a\",\"bb\",\"ccc\"],\"box\":{{\"w\":{i},\"h\":2}}}}",
                i % 1000,
                i % 77
            ));
            i += 1;
        }
        out.push(']');
        out
    }

    /// `cargo test --release -p <crate> -- --nocapture r64_bench`; with
    /// `IRON_TIME_BUDGETS` set the median is held to a budget.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn r64_bench_parse_1mib() {
        let text = bench_document();
        let mut times = Vec::new();
        for _ in 0..25 {
            let start = std::time::Instant::now();
            let value = std::hint::black_box(parse(std::hint::black_box(&text)));
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            assert!(value.is_ok());
        }
        times.sort_by(|a, b| a.total_cmp(b));
        println!(
            "R64_BENCH {} bytes median {:.3} ms min {:.3} ms",
            text.len(),
            times[times.len() / 2],
            times[0]
        );
        if time_budgets() {
            // About 6.3 ms (release, Windows); the limit leaves room
            // for a slower run.
            let median = times[times.len() / 2];
            assert!(median < 16.0, "1 MiB parse: {median:.3} ms");
        }
    }
}
