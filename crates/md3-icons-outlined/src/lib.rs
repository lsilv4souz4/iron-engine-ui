//! # md3-icons-outlined
//!
//! **Depends on:** no other workspace crate.
//!
//! The Material Symbols Outlined variable font (Google, Apache-2.0), split from
//! `md3-icons` so each style is a package of its own. Use it through
//! `md3-icons` (feature `symbols-outlined`), not directly.
//!
//! The file is `assets/Outlined.ttf`. The feature `embed` puts it in the binary
//! as [`FONT`]; without it this crate is empty and only carries the file,
//! which `iron icons` reads to build the app's own subset.
#![no_std]
#![forbid(unsafe_code)]

/// The whole font. One `static`, so it is one symbol in the executable: a
/// literal inside a function is copied into every crate that inlines it.
#[cfg(feature = "embed")]
pub static FONT: &[u8] = include_bytes!("../assets/Outlined.ttf");
