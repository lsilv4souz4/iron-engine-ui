//! Small, dependency-free helpers shared by the Iron Engine UI crates.
//!
//! Helpers that each crate used to copy: a JSON
//! writer, base64, percentiles and the text of a panic payload. They live
//! here once, tested once.
//!
//! **Depends on:** no other workspace crate. No threads, no global state.

pub mod base64;
pub mod bind_policy;
pub mod json;
mod json_read;
mod json_tree;
pub mod panic;
pub mod sha256;
pub mod stats;

pub use panic::panic_text;
