//! Target-specific code of the gallery, behind `cfg` in one place.
//!
//! Pages, catalog and app are the same on desktop and web; only the small
//! pieces below differ: where the docking layout is stored, the hot reload
//! file watchers of the declarative page, the `--dev-state` file (desktop)
//! and the browser entry point (web). Probes (`load_probe`, `timer_probe`)
//! keep their own small `cfg` blocks since most of their code is shared.

#[cfg(not(target_arch = "wasm32"))]
pub mod dev_state;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{dock_persistence, watch_declarative};

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod web_services;
#[cfg(target_arch = "wasm32")]
pub use web_services::{dock_persistence, watch_declarative};

/// Android entry (`android_main`) of the debug package that
/// `tools/package-gallery-android.sh` assembles for `iron test --android`.
mod android;
