//! The JSON value of glTF files: no serde. The reader is the shared strict one
//! (`iron_engine_runtime::common::json`), with size and depth limits so a hostile
//! file cannot exhaust memory or the stack; numbers are `f64` (glTF needs
//! nothing wider).

use iron_engine_runtime::common::json::{
    parse_into, DuplicateKeys, JsonBuilder, ObjectMembers, ParseError, ParseOptions,
};

/// A parsed JSON value. Object members keep their file order.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// Any number.
    Num(f64),
    /// A string.
    Str(String),
    /// An array.
    Arr(Vec<Json>),
    /// An object.
    Obj(Vec<(String, Json)>),
}

const MAX_DEPTH: usize = 128;

impl Json {
    /// Member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Obj(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Num(n) => Some(*n),
            _ => None,
        }
    }

    /// The number as a non-negative integer index or count.
    pub fn as_usize(&self) -> Option<usize> {
        let n = self.as_f64()?;
        (n >= 0.0 && n.fract() == 0.0 && n <= usize::MAX as f64).then_some(n as usize)
    }

    /// The number as `f32`.
    pub fn as_f32(&self) -> Option<f32> {
        self.as_f64().map(|n| n as f32)
    }

    /// The string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The array items (empty for anything else).
    pub fn items(&self) -> &[Json] {
        match self {
            Self::Arr(items) => items,
            _ => &[],
        }
    }

    /// `n` numbers of an array, as `f32`.
    pub fn f32s<const N: usize>(&self) -> Option<[f32; N]> {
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

/// Parses a JSON document; the error has only the message (see
/// [`parse_located`] for the line and column).
pub fn parse(text: &str) -> Result<Json, &'static str> {
    parse_located(text).map_err(|e| e.message)
}

/// Parses a JSON document with the shared strict reader
/// (`iron_engine_runtime::common::json`).
///
/// A repeated member name is allowed and the last value wins, as `JSON.parse`
/// does: RFC 8259 only says names SHOULD be unique, glTF 2.0 adds no rule of
/// its own, and other viewers load such files, so refusing them here would
/// make a model that works elsewhere fail. The text is limited to
/// [`MAX_JSON_INPUT`](super::MAX_JSON_INPUT) bytes and [`MAX_DEPTH`] levels.
pub fn parse_located(text: &str) -> Result<Json, ParseError> {
    let options = ParseOptions::new()
        .max_input(super::MAX_JSON_INPUT)
        .max_depth(MAX_DEPTH)
        .duplicate_keys(DuplicateKeys::LastWins);
    parse_into(text, &options, &mut Build)
}

/// Builds [`Json`] (objects as ordered pairs) straight from the shared reader.
struct Build;

impl JsonBuilder for Build {
    type Value = Json;
    type Array = Vec<Json>;
    type Object = ObjectMembers<Json>;

    fn null(&mut self) -> Json {
        Json::Null
    }
    fn boolean(&mut self, value: bool) -> Json {
        Json::Bool(value)
    }
    fn number(&mut self, value: f64) -> Json {
        Json::Num(value)
    }
    fn string(&mut self, value: String) -> Json {
        Json::Str(value)
    }
    fn array(&mut self) -> Vec<Json> {
        Vec::new()
    }
    fn array_push(&mut self, array: &mut Vec<Json>, item: Json) {
        array.push(item);
    }
    fn array_end(&mut self, array: Vec<Json>) -> Json {
        Json::Arr(array)
    }
    fn object(&mut self) -> ObjectMembers<Json> {
        ObjectMembers::new()
    }
    fn object_insert(
        &mut self,
        object: &mut ObjectMembers<Json>,
        key: String,
        value: Json,
    ) -> bool {
        object.insert(key, value)
    }
    fn object_end(&mut self, object: ObjectMembers<Json>) -> Json {
        Json::Obj(object.into_entries())
    }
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
