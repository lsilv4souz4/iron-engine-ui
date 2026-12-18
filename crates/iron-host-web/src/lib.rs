//! # iron-host-web
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `iron-engine-core` (the key table read by the text input rules;
//! the widget tree, on wasm32), `iron-host-winit` (the event loop and the
//! window, on wasm32), `iron-engine-runtime` (telemetry, on wasm32) and
//! `iron-platform-web` (browser services, on wasm32). Never the facade above it.
//! The declarative JS exports moved to `iron-web`.
//!
//! Browser host glue for Iron Engine UI. The window, the canvas, the
//! `devicePixelRatio`, the `ResizeObserver` and the pointer, keyboard and wheel
//! events come from winit's web backend; the frame loop is its
//! `requestAnimationFrame` scheduling, which only runs while a redraw has been
//! requested. This crate adds what the page itself must provide:
//!
//! * the monotonic clock (`performance.now()`) and the wall clock
//!   (`Date.now()`) for `iron_engine_core::time`;
//! * the single-thread task spawner (`spawn_local`) that drives the
//!   asynchronous GPU initialization;
//! * `console` as the sink of host messages, and a panic hook that prints to
//!   the console before the module aborts;
//! * the embedded font (no system font scan exists in a browser), plus the
//!   browser's Canvas 2D text for emoji and scripts it lacks;
//! * the text input bridge: a hidden `<input>` that follows the focused text
//!   widget so IME composition, soft keyboards, dictation, paste and copy work
//!   (`text_input` holds the testable translation rules);
//! * the pointer position of `wheel`/`pointerdown`/`pointerup`/`click`
//!   (winit delivers those without one);
//! * the web accessibility mirror, activated on demand;
//! * a notice on the page when the app cannot go on (no WebGPU, a GPU that
//!   cannot be recovered, a panic), with a "Reload" action the app can replace
//!   (`notice`);
//! * a frame probe (`iron_probe_json`) so a page can prove it idles at zero
//!   redraws.
//!
//! Rule kept here: no JS closure is allocated per frame. Every closure below
//! is created once, at `init` time, or once per subscription.
//!
//! On targets other than `wasm32` only [`text_input`] exists (pure rules, tested
//! on the desktop).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::{init, iron_probe_json, run, try_run};
#[cfg(target_arch = "wasm32")]
mod a11y;
#[cfg(target_arch = "wasm32")]
mod file_drop;
#[cfg(target_arch = "wasm32")]
mod ime_bridge;
#[cfg(target_arch = "wasm32")]
mod notice;
#[cfg(target_arch = "wasm32")]
mod pointer_position;
#[cfg(target_arch = "wasm32")]
pub use a11y::{iron_a11y_enable, iron_a11y_json};
#[cfg(target_arch = "wasm32")]
pub use notice::{set_notice_handler, show_notice, Notice, NoticeKind};

pub mod text_input;
