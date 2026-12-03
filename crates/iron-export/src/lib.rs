//! Store packages of Iron Engine UI apps, written in pure Rust.
//!
//! Each store has its own container and its own rules; this crate holds
//! them, so an app is packaged without the platform SDK's packaging tools:
//!
//! - [`msix`]: an unsigned MSIX for Windows 10/11 desktop apps
//!   (`AppxManifest.xml`, `AppxBlockMap.xml`, `[Content_Types].xml` and the
//!   payload, in the ZIP the MSIX format accepts).
//! - [`aab`]: an Android App Bundle for a `NativeActivity` app without
//!   Java code (`BundleConfig.pb`, the protobuf manifest and resource
//!   table of aapt2, native libraries per ABI and assets).
//! - [`ios`] and [`macos`]: the structure of an IPA and of a `.app`/`.pkg`,
//!   documented, whose `build()` returns [`ExportError::Unsupported`] until
//!   those devices are covered.
//!
//! Nothing here signs a package or talks to a store: a package made here is
//! for checking on a development machine. Signing and upload are listed per
//! store in each module.
//!
//! **Depends on:** `iron-engine-core` (ZIP writer, CRC-32 and DEFLATE of
//! `iron_engine_core::archive`; the PNG codecs of `iron_engine_core::image` for the logo
//! sizes) and `iron-engine-runtime` (SHA-256 and base64 of `iron_engine_runtime::common`).
//!
//! No third-party crate is used.

pub mod aab;
mod error;
pub mod image;
pub mod ios;
pub mod macos;
pub mod msix;
mod path;
pub mod xml;

pub use error::ExportError;
