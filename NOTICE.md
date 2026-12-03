# Notices

Iron Engine UI
Copyright (c) 2026 iron_engine_ui contributors

Licensed under the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at the option of the recipient.

## Third-party material included

These files keep their original license. The notices must accompany
any distribution.

| Material | Where | License | Provenance |
|---|---|---|---|
| Material Symbols (Google) | `crates/md3-icons/assets/material-symbols/` (catalog) and `crates/md3-icons-{outlined,rounded,sharp}/assets/` (fonts) | Apache-2.0 (`LICENSE` in the folder) | `provenance.json` in the folder |
| Geist (Vercel) | `crates/md3-fonts/assets/geist/` | SIL OFL 1.1 | `provenance.json` in the folder |
| Roboto (Google) | `crates/md3-fonts/assets/roboto/` | SIL OFL 1.1 | `provenance.json` in the folder |
| PngSuite (tests) | `crates/iron-engine-core/tests/data/pngsuite/` | Free use, see `provenance.json` | `provenance.json` in the folder |
| HctSolver from material-color-utilities (Google, Copyright 2021 Google LLC), ported to Rust | `crates/md3-design/src/color/hct_solver.rs` | Apache-2.0 | file header |
| winit 0.30.13 (rust-windowing, Apache-2.0), modified copy published as the crate `iron-engine-winit`: Android delivers mouse wheel, hover and can leave the Back key to the system; Windows has a custom title bar and popup windows; the web delivers modifiers before the key | `third_party/winit` (changes in `src/window.rs`, `src/platform/android.rs`, `src/platform_impl/android/mod.rs`, `src/platform_impl/web/event_loop/window_target.rs` and `src/platform_impl/windows/{event_loop,window,window_state}.rs`, marked "Iron Engine") | Apache-2.0 | `third_party/winit/LICENSE` |

## Dependencies

The third-party crates used by the library have permissive licenses (MIT,
Apache-2.0 and similar), compatible with the license of the library. The full list comes from `Cargo.lock`; `iron bundle` copies the
license texts of each dependency into the application package.

On Linux, the WebView uses system libraries (WebKitGTK 6 and GTK 4,
LGPL), dynamically linked and installed by the
package manager; they do not go inside the package. On Windows and
macOS, WebView2 and WKWebView are also part of the system.
