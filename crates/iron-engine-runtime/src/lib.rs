//! # iron-engine-runtime
//!
//! **Depends on:** `iron-thread-store` (per-thread values).
//!
//! Everything an Iron Engine UI program needs before (or without) a window,
//! in one crate: the common helpers, the observer, the guardian
//! and the conductor:
//!
//! - [`conductor`]: orchestrated concurrency in the model of Swift's actors
//!   (`MainConductor`, `Conductor`, replies, cancellation, timers, virtual
//!   time, the executor); `conductor::distributed` behind the `distributed`
//!   feature.
//! - [`observe`]: the debug and telemetry observer (frames, queues, CPU, GPU,
//!   action latency, health checks, JSON and Perfetto export) and the faults.
//! - [`guardian`]: the application-wide cleanup guardian (leases, failure
//!   containment, deferred release, memory pressure, leak report).
//! - [`common`]: small dependency-free helpers (JSON writing, base64,
//!   percentiles, panic payload text).
//!
//! No third-party dependencies; everything compiles for `wasm32-unknown-unknown`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod common;
pub mod conductor;
pub mod guardian;
pub mod observe;
pub mod reentrancy;

/// Compiles and runs the README's Rust blocks as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
