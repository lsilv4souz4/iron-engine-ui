//! Stable C ABI of Iron Engine UI.
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-ui` (the UI facade).
//!
//! The header is `include/iron_ffi.h`. Design:
//!
//! - **Handles**: `IronApp*` is opaque, created by `iron_app_new` and
//!   released by `iron_app_free`. Nothing else is ever allocated for the
//!   caller: strings come back through caller-owned buffers. Release each
//!   handle exactly once and never use it afterwards; a second free or a use
//!   after free is answered with `IRON_ERR_INVALID` (best effort, through a
//!   registry of live handles).
//! - **Errors**: every fallible call returns an `IronStatus` (`IRON_OK` = 0).
//!   The message of the last failure on the calling thread is copied out by
//!   `iron_last_error`.
//! - **Strings**: UTF-8, NUL-terminated, borrowed only for the duration of
//!   the call. Output buffers receive a NUL-terminated copy (truncated, if
//!   needed, on a character boundary, so still valid UTF-8) and the full
//!   length; a short buffer gives `IRON_ERR_BUFFER`.
//! - **Threading**: an app belongs to the thread that created it (the UI
//!   thread). Calls from any other thread return `IRON_ERR_THREAD` and touch
//!   nothing; `iron_app_free` from another thread is refused (leaks).
//! - **Callbacks**: `iron_app_set_callback(app, cb, user_data)`. The callback
//!   runs on the UI thread with an `IronEvent` whose strings are valid only
//!   during the call; it may call any `iron_app_*` function on the same app
//!   (events raised meanwhile are queued, never nested) except
//!   `iron_app_free`, which is refused while a callback or the run loop is
//!   active.
//! - **Panics** never cross the boundary: each entry point runs inside
//!   `catch_unwind` and reports `IRON_ERR_PANIC`.
//! - **Accessibility**: the widgets built from a screen are the regular
//!   Material components, with the same accessibility tree (AccessKit on the
//!   desktop) as a Rust app; `iron_app_activate` uses the same activation
//!   path as a pointer, keyboard or screen-reader press.

#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

// Every entry point relies on `catch_unwind` to keep panics from
// crossing the C boundary. With `panic = "abort"` there is nothing to catch:
// a panic would kill the host process. Refuse to build instead of shipping a
// library that breaks its own promise.
#[cfg(all(panic = "abort", not(target_arch = "wasm32")))]
compile_error!(
    "iron-ffi cannot be built with `panic = \"abort\"` (for example the `release-min` \
     profile): its C entry points use `catch_unwind` to turn panics into \
     IRON_ERR_PANIC, and with abort a panic would terminate the host process. Build the \
     library with the `release` profile (or `dev`) instead."
);

#[cfg(not(target_arch = "wasm32"))]
pub mod abi;

/// ABI version: bumped only on incompatible changes.
pub const IRON_ABI_VERSION: u32 = 1;
