# Iron Engine UI

[![Rust 1.90+](https://img.shields.io/badge/rust-1.90%2B-blue.svg)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

Rust library for native interfaces with more than **140 Material Design 3 components**, Flexbox/Grid layout, spring-based motion and panel docking. It renders on the GPU with SDF shaders and keeps `unsafe` out of the UI code. Every app can carry a built-in **MCP server**, so AI agents and end-to-end tests drive the real running app.

![The Iron Gallery home page: navigation rail, search, and cards that open live component examples](.github/images/gallery-home.png)

> **Version 0.1, in development.** **Windows** and **Android** are the tested platforms. Linux, macOS and iOS have platform code that has not been run yet. `iron-engine-ui` compiles to `wasm32` and the gallery runs in Chrome/Edge with WebGPU (see [examples/iron-gallery/README.md](examples/iron-gallery/README.md)).

## Built-in MCP: agents and tests drive the real app

An Iron Engine UI app can run a [Model Context Protocol](https://modelcontextprotocol.io) server inside itself (crate [`iron-mcp`](crates/iron-mcp/README.md), feature `mcp` of `iron-engine-ui`). An AI agent or a test script talks to the live app. It does not use a mock, and it does not guess from screen pixels.

- **It reads the app as it is:**
  - the accessibility tree: roles, labels, values, states and ids that stay stable for the run;
  - the theme tokens and the current page;
  - telemetry and window captures.
- **It acts like a user:** focus, click, type, key chords, scroll, select, navigate and app commands. It finds nodes by id, label or role.
- **It waits for frames, not timers:** `wait_for_frame` and `wait_for` answer after the next settled frame, so scripts need no fixed sleeps.
- **One server for production and tests:**
  - in a shipped app, it gives end users automation;
  - in a development build it adds screenshot baselines, `assert`, environment changes (theme, locale, direction, motion), logs and fault reports.
- **It is off by default:** it runs only when the app's security profile allows it.
  - HTTP listens on loopback only and needs a per-session token.
  - Every tool belongs to a scope (read, interact, environment, debug, capture), and each session gets only the scopes granted to it.
  - The server also applies a rate limit and session expiry, and passwords are always masked.
  - An audit log records every call and every refusal.
- **It is written in-house:** its own JSON-RPC 2.0 and JSON code, with no third-party crates. It talks over stdio, over loopback HTTP, or, in the browser, through a JS function.

The `iron test` command turns the server into end-to-end tests. It launches the app, connects to its MCP server and runs JSON scripts step by step. It runs on the desktop and on Android (through `adb`), and it has a web mode that uses headless Chrome. A script reads like what a person does:

```json
{
  "name": "From home, open a category and reach a page",
  "page": "home",
  "steps": [
    { "tool": "click", "arguments": { "label": "Buttons and FAB" }, "expect_effect": true },
    { "tool": "wait_for", "arguments": { "label": "Restore demo", "timeout_ms": 3000 } },
    { "tool": "click", "arguments": { "label": "Components", "role": "link" }, "expect_effect": true },
    { "tool": "read_faults", "arguments": { "expect_none": true } }
  ]
}
```

In this script:
- `expect_effect` fails the step if the click does not change the screen;
- `read_faults` fails if the app recorded any fault.

The gallery's scripts are in [examples/iron-gallery/scripts](examples/iron-gallery/scripts). The full test battery (`tools/battery.sh`) runs them on Windows and Android:

```powershell
cargo run --release -p iron-engine-cli -- test examples/iron-gallery/scripts --launch target/release/iron-gallery.exe --platform desktop
```

## Crates

Each box is a layer and lists its crates. An arrow means "depends on". Dashed arrows are optional (features) or only for one target.

```mermaid
flowchart TD
    subgraph APPS["Apps and bindings"]
        GAL["iron-gallery<br/>(showcase; public API only)"]
        FFI["iron-ffi<br/>(stable C ABI)"]
        JS["iron-js / iron-web<br/>(JavaScript and &lt;canvas&gt;)"]
        ROUTER["iron-router<br/>(typed navigation)"]
    end
    UI["iron-engine-ui<br/>(facade + prelude)"]
    subgraph OPT["Optional features"]
        MCP["iron-mcp<br/>(MCP server for agents and tests)"]
        CHARTS["md3-charts"]
        S3D["iron-scene3d<br/>(glTF, PBR)"]
        VIDEO["iron-video"]
        WV["iron-webview<br/>+ webview-core, -windows, -macos, -linux, -web"]
    end
    subgraph HOSTS["Hosts"]
        HOST["iron-host-winit<br/>(windows, input, frame loop, native accessibility)"]
        HWEB["iron-host-web<br/>(browser, WebGPU)"]
    end
    subgraph GPU["Renderer"]
        WGPU["iron-gpu-wgpu<br/>(pipelines, materials, GPU text)"]
        GCACHE["iron-gpu-cache<br/>(pipeline cache on disk)"]
    end
    subgraph WIDGETS["Components"]
        COMP["iron-components<br/>(MD3 widgets, services, docking UI)"]
        CTRL["iron-controls<br/>(basic controls)"]
        DATA["iron-components-data<br/>(grids, trees, lists)"]
        DOC["iron-components-document<br/>(editors, rich text)"]
        SEC["iron-security<br/>(profiles, audit log)"]
        TEXT["iron-text<br/>(rich text, Markdown, highlighting)"]
    end
    subgraph CORE["Core (no GPU, no window; compiles to wasm32)"]
        ICORE["iron-engine-core<br/>(reactivity, widget tree, CSS, text, scene, docking model)"]
        LAYOUT["iron-layout<br/>(own flexbox and grid engine)"]
        SEM["iron-semantics<br/>(accessibility tree, shared types)"]
        RT["iron-engine-runtime<br/>(conductors, telemetry, guardian)"]
    end
    subgraph DESIGN["Design"]
        DES["md3-design<br/>(HCT color, tokens, motion, theme, metrics)"]
        ICONS["md3-icons"]
        FONTS["md3-fonts"]
    end
    subgraph PLAT["Platform"]
        PD["iron-platform-detect<br/>(picks the implementation)"]
        PIMPL["iron-platform-windows, -android, -macos,<br/>-linux, -ios, -unix, -web"]
        PL["iron-platform<br/>(contracts, mocks, honest stubs)"]
    end
    APPS --> UI
    UI -.-> OPT
    UI --> HOSTS
    MCP --> HOST
    S3D --> WGPU
    VIDEO --> WGPU
    WV --> COMP
    CHARTS --> ICORE
    HOSTS --> GPU
    HOSTS --> WIDGETS
    GPU --> CORE
    GPU --> PLAT
    WIDGETS --> CORE
    CORE --> DESIGN
    HOSTS --> PLAT
    WIDGETS --> PLAT
    PD -. "one per target" .-> PIMPL
    PIMPL --> PL
```

Tools, outside the library: `iron` (command line: `iron test`, `iron serve`, `iron bundle`, `iron icons`), `iron-dev` (live preview), `iron-guide` (user guide site) and `iron-export` (store packages: MSIX and Android App Bundle, written in pure Rust).

- **Central appearance:** `md3-design` is the only place that defines appearance (color, shape, density, motion, component metrics). `iron-engine-ui` (the facade) re-exports it as `iron_engine_ui::design`; it depends on neither GPU nor window and compiles to `wasm32-unknown-unknown`. See [crates/md3-design/README.md](crates/md3-design/README.md).
- **Memory safety:** the workspace denies `unsafe_code`, and the core, layout, renderer, host, component, design and runtime crates forbid it outright (`#![forbid(unsafe_code)]`). The `unsafe` needed for operating system and driver calls is isolated in a few crates and allowed per module there:
  - Win32/DXGI (`iron-platform-windows`), JNI (`iron-platform-android`) and the Apple frameworks (`iron-platform-macos`, `iron-platform-ios`);
  - the WebView backends;
  - the Vulkan bridges of `iron-video` and `iron-gpu-cache`;
  - the C ABI of `iron-ffi`.
- **Platform contracts:** they live in `iron-platform`, which has no dependencies and compiles to `wasm32`. A missing service answers `Unsupported` instead of pretending to work.
  - In the browser, `iron-platform-web` implements preferences, `localStorage` storage, clipboard, URL opening and `DomSemantics` (a DOM mirror of the accessibility tree).
  - In the browser, native dialogs, the GPU memory budget and native windows still answer `Unsupported`.
  - See [crates/iron-platform/README.md](crates/iron-platform/README.md).
- **Main dependencies:** winit 0.30 (our modified copy, the crate `iron-engine-winit`: Android mouse wheel, hover and Back, Windows title bar and popups), wgpu 30, swash 0.2, fontdb 0.24 and accesskit 0.25 with its platform adapters (optional). Layout is our own engine (`iron-layout`); Taffy appears only as a development dependency, for a speed comparison.

## Status by feature

"Implemented" means code in the library. "Test" means an automated test passes. "Native acceptance" means a check in a real window by a person; no automated test replaces that column.

| Feature | Implemented | Test | Native acceptance |
|---|---|---|---|
| MD3 components, more than 140 (buttons, fields, selection, cards, table, menus, modal, pickers, navigation, progress, carousel) | Yes, partial catalog of M3 Expressive | Yes | Pending |
| Fields: `Md3TextField` (filled/outlined, input group), text area, number with locale, mask, password, OTP, rating, range and vertical slider, chips, autocomplete | Yes | Yes | Pending |
| Containment: accordion, disclosure, panel, fieldset, expansion panel, breadcrumb, stepper, tabs with panels, toolbar, split pane | Yes | Yes | Pending |
| Overlays: popover, confirmation and dialog service, notification queue, inline alert, skeleton, blocker, in-place edit, back to top, deferred mount | Yes | Yes | Pending |
| Menus: menu bar, cascading, panel and mega menus, command palette | Yes | Yes | Pending |
| Data: virtual list and grid, data grid (levels 1 to 4: sorting, pager, pinned columns, filters, editing, clipboard, grouping, totals, CSV), lazy tree, treegrid | Yes | Yes | Pending |
| Media: `Md3Image` (own PNG and BMP, feature `image-png`), avatar and group, meters, timeline; external texture and 2D canvas | Yes | Yes | Pending |
| Charts (`md3-charts`, feature `charts`, off by default): line, area, bars, scatter, pie, donut, zoom and pan, CSV and PNG | Yes | Yes | Pending |
| Embedded fonts: Geist (default, feature `font-geist`) and Roboto (fallback, `font-roboto`), variable weight | Yes | Yes | Pending |
| Flexbox/Grid layout, density and text at 200% | Yes | Yes | Pending |
| Spring motion and animated transforms | Yes | Yes | Pending |
| Materials with blur and continuous corners | Yes | Yes (offscreen pixels) | Pending |
| Docking: splits, tabs, floating, persistence | Yes, with known defects | Yes | Pending |
| Docking between native windows | Yes, Windows only | Yes (state machine) | Pending |
| Accessibility (AccessKit on desktop; DOM mirror in the browser) | Partial | Yes (semantic tree and DOM plan) | Pending (Narrator/NVDA; NVDA/VoiceOver/TalkBack on the web) |
| IME and international text | Partial | Yes (synthetic corpus) | Pending |
| Reactivity (`Signal`, `Computed`, `Effect`) | Yes; retained layout and dirty flags exist (partial) | Yes | n/a |
| Idle without redraw | Yes: idle probe with 0 frames and about 0% CPU | Yes | Pending |
| Conductor: timers, urgent and normal queues, Io and Compute executors | Yes | Yes | Pending |
| Per-run telemetry (native and web JSON) | Yes | Yes | Pending |
| Probes: `--idle-probe`, `--timer-probe`, `--load-probe` | Yes | Yes | Pending |
| Windows | Yes | Yes | Pending |
| Android | Yes | Yes (gallery package and scripts in the battery) | Pending |
| Linux, macOS, iOS | Code exists, never run | No | No |
| Browser (wasm32/WebGPU) | Yes: `iron-engine-ui` compiles to `wasm32` and the gallery runs in Chrome/Edge | Compilation and pure rules on desktop | Pending |

## Quick start

The examples below are files compiled by the test suite; the full code is in `crates/iron-engine-ui/examples/`.

- [`readme_quickstart.rs`](crates/iron-engine-ui/examples/readme_quickstart.rs): a form with a button that updates a text through a `Signal`.
- [`readme_docking.rs`](crates/iron-engine-ui/examples/readme_docking.rs): a workspace with two docked panels.

```powershell
cargo run --release -p iron-engine-ui --example readme_quickstart
cargo run --release -p iron-engine-ui --example readme_docking
```

Features of the `iron-engine-ui` facade: the default turns on `native-accessibility`, `font-geist`, `font-roboto` and `image-png`. `charts` (charts, `iron_engine_ui::charts`) and `symbols-outlined`/`symbols-rounded`/`symbols-sharp` (Material Symbols fonts) are optional:

```toml
iron-engine-ui = { path = "crates/iron-engine-ui", features = ["charts"] }
```

Without `font-geist` and `font-roboto`, text uses the system fonts.

The API documentation, with contracts and limitations, is in [crates/iron-engine-ui/README.md](crates/iron-engine-ui/README.md).

## Gallery

From the repository root:

```powershell
cargo run --release -p iron-gallery
```

`run_gallery.bat` opens the already built executable, and `run_gallery_web.bat` opens the web version (local server at 127.0.0.1:8765 and Chrome or Edge). `setup_shortcut.ps1` creates the Desktop shortcuts "Iron Gallery - Tests" (native) and "Iron Gallery Web", both with the icon from `examples/iron-gallery/assets`. The gallery has a navigation rail (Home, Components, Animations and Foundations) with a drawer that groups the pages by category in an accordion, a home page with the most used pages and the categories, a command palette with search on Ctrl+K and a settings popover for text, density, contrast, font and motion; Typography and Surfaces and color are in the Foundations section. A guide to exploring it is in [examples/iron-gallery/README.md](examples/iron-gallery/README.md).

## Verification

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo test --workspace --doc --locked
cargo test -p iron-engine-ui --no-default-features --locked
```

The GPU replay suites need a graphics adapter; on Windows, WARP works as a fallback. The full battery (Windows and Android) runs with `sh tools/battery.sh`. There is no CI server triggered on every push.

## Feedback

Bug reports and suggestions are welcome as issues. The project does not accept code contributions: every change is written by the maintainer, and pull requests are turned off. See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems privately, as described in [SECURITY.md](SECURITY.md).

If you want to support the work financially, you can do it through [GitHub Sponsors](https://github.com/sponsors/lsilv4souz4). A sponsorship supports the project as a whole and carries no promised rewards or commitments.

## License

Dual license, at the user's option: [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE). It applies to any use, including closed-source applications and app stores, at no cost.

Third-party notices are in [NOTICE.md](NOTICE.md). The Material Symbols fonts embedded by feature are Apache 2.0 from Google; provenance in [crates/md3-icons/assets/material-symbols/provenance.json](crates/md3-icons/assets/material-symbols/provenance.json).
