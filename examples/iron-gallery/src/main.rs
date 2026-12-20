//! # Iron Gallery · Material Design 3 Showcase
//!
//! Interactive reference app that demonstrates the components and animations of the `iron-engine-ui` library.
//! The binary is desktop-only; the browser build uses the library entry
//! (`platform::web::start`), so on `wasm32` this `main` is empty.
// Demo/tool binary, not library code; indices come from its own fixed data.
#![allow(clippy::indexing_slicing)]

#[cfg(not(target_arch = "wasm32"))]
mod desktop;
#[cfg(not(target_arch = "wasm32"))]
mod idle_probe;
#[cfg(not(target_arch = "wasm32"))]
mod latency_probe;
#[cfg(not(target_arch = "wasm32"))]
mod motion_trace;
#[cfg(not(target_arch = "wasm32"))]
mod telemetry_file;
#[cfg(not(target_arch = "wasm32"))]
mod transition_probe;

#[cfg(all(feature = "count-allocations", not(target_arch = "wasm32")))]
#[global_allocator]
static ALLOCATOR: iron_platform_detect::alloc::CountingAllocator =
    iron_platform_detect::alloc::CountingAllocator;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    desktop::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
