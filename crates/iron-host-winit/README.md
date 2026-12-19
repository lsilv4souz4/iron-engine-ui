# iron-host-winit

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget tree, scene, events), `iron-components` (component library), `iron-gpu-wgpu` (GPU renderer), `iron-gpu-d3d11` (light renderer on Windows), `iron-gpu-cache` (pipeline cache on disk), `iron-video` (zero-copy video frames), `iron-platform` (platform contracts), `iron-platform-detect` (current platform services and the system accessibility adapter), `iron-platform-android` (Android services, on Android), `iron-engine-winit` (winit 0.30.13 as this project builds it; the library is still named `winit`).

winit host of Iron Engine UI: it creates the windows, receives input, builds
the scene from the widget tree and hands it to the renderer.

What lives here:

- `app::WinitApp` (alias `App`): main window and secondary windows, frame loop
  with GPU admission, pointer, keyboard and touch input, IME, system
  preferences, GPU recovery and native panel dragging. The code is split into
  `app/{handler, scene, input, native_drag, gpu, visibility, secondary,
  conductor, system_preferences, page_host}`.
- `web_bridge`: IME and semantics state that the page host (browser)
  queries; `iron-host-web` holds the DOM bindings.
- `native_accessibility` (feature `native-accessibility`, default): AccessKit
  bridge over the portable accessibility tree of `iron-engine-core`.
- `log`: single point for host messages (`set_log_sink`).
- Re-exports the windowless states from `iron-engine-core`: `lifecycle`, `pacing`,
  `gestures`, `recovery`.

## Boundary

It depends on `iron-engine-core`, `iron-components` (docking enabled), `iron-gpu-wgpu`,
`iron-engine-runtime`, platform contracts, `winit`, `wgpu`,
`raw-window-handle` and, optionally, `accesskit`. It does not depend on
`iron-engine-ui` (the facade sits above) or on browser crates;
`tests/boundary.rs` checks this. It compiles for `wasm32-unknown-unknown`
(winit uses the web backend), where `iron-host-web` drives it.

Whoever uses the engine normally imports through `iron_engine_ui::window` and
`iron_engine_ui::core::native_accessibility`, which re-export this crate at the
same paths as before.

## UI thread stack

The loop, the layout and the painting run on the thread that calls `run()`. On
Windows it has a 1 MB stack by default (Linux and macOS: 8 MB), and a `debug`
build of a deep screen overflows that 1 MB. The executable should reserve 8 MB
in its `build.rs` (`cargo:rustc-link-arg-bins=/STACK:8388608`, only on
`windows`/`msvc`), as the gallery does; in `debug`, the host warns once
when the thread has less than that.

## Layout outside the tree

A widget whose `layout` reads state that changes outside the tree (a model
that another thread updates) gets no dirty mark, and with the retained tree the
frame reuses the previous layout. Whoever changes that state posts a job through
`MainHandle` and calls `MainContext::request_layout()`: every window lays out
again once and redraws. Changes through `Signal`, `Bind` or
`mark_dirty` do not need this.

No `#![warn(missing_docs)]`: the inherited public surface still has many
undocumented items.
