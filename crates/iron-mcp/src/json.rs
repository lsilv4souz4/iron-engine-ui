//! Small JSON value and writer: [`Json`] lives in
//! `iron_engine_runtime::common::json`, next to the reader (strict RFC 8259,
//! line and column in errors). Limits: 1 MiB input, nesting depth 64.
//! Numbers are `f64`.

pub use iron_engine_runtime::common::json::{Json, JsonParseError};
