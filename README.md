# Iron Engine UI

**Native, GPU-rendered Material Design 3 interfaces in pure Rust — with a built-in MCP server so AI agents and tests drive the real app.**

[![crates.io](https://img.shields.io/crates/v/iron-engine-ui.svg)](https://crates.io/crates/iron-engine-ui)
[![docs.rs](https://img.shields.io/docsrs/iron-engine-ui)](https://docs.rs/iron-engine-ui)
[![Rust 1.90+](https://img.shields.io/badge/rust-1.90%2B-blue.svg)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Live gallery](https://img.shields.io/badge/live%20gallery-WebGPU-7c4dff.svg)](https://lsilv4souz4.github.io/iron-engine-ui/)

**[Try the live gallery in your browser](https://lsilv4souz4.github.io/iron-engine-ui/)**: every component running from WebAssembly (needs WebGPU: a recent Chrome or Edge).

[![The Iron Gallery home page: navigation rail, search, and cards that open live component examples](.github/images/gallery-home.png)](https://lsilv4souz4.github.io/iron-engine-ui/)

> **Version 0.6, pre-1.0:** the API still changes between minor versions (see [CHANGELOG.md](CHANGELOG.md)). **Windows** and **Android** are the tested platforms; the browser build (wasm32 + WebGPU) runs in Chrome and Edge. Linux, macOS and iOS have platform code that compiles but has not been run yet.

## Why Iron Engine UI

| | What you get |
|---|---|
| **AI agents and E2E tests drive the real app** | An optional MCP server inside your app exposes the live accessibility tree, theme and telemetry, and acts like a user (click, type, scroll, navigate). It also explains: each widget knows the line of code that created it, each frame the action behind it, each problem comes with its evidence, and the state of the app can be saved and restored. `iron test` turns it into end-to-end scripts on desktop (also without a window), Android and the browser. Off by default, loopback-only, token and scope protected, every call audited. |
| **A complete Material Design 3 kit** | More than 140 components: fields with validation (sync and async), selects with multiple choice and filter, date and time pickers with limits and 12 calendar systems, data grid, treegrid, menus, dialogs, charts and panel docking (also across native windows). |
| **Modern materials and motion** | Glass that bends light at its rim, adapts to what is behind it, joins and fades (progressive blur); handles that turn into a lens while held; mesh gradients, particles, glow, vector animation files and your own WGSL effects; springs, shared-element and zoom transitions, components in perspective. The theme turns them on for the whole app; reduced motion and reduced transparency are respected. |
| **One theme, any character** | `md3-design` is the single source of color (HCT), shape, density, motion and component metrics. Four visual profiles (default, glass, crisp, minimal) change the look of the whole app in one line, and any mixture of their facets is a profile too. Local overrides are explicit (`ThemeScope`, per-instance style), so an app stays consistent by default. |
| **Screens that load when needed** | Blocks and whole screens can wait until they are visible, idle, touched or asked for, with a placeholder, a loading state that never flashes, and an error that can try again. The idle loop draws nothing when nothing changes. |
| **Safe by default** | `unsafe` is denied in the workspace and forbidden in the core, layout, wgpu renderer, host, component and design crates; operating system and graphics driver calls are isolated in the platform crates, the Direct3D 11 renderer and the video bridge. |
| **Few dependencies, in-house core** | Layout, JSON, JSON-RPC, the MCP server, PNG/BMP decoding and store packaging (MSIX, Android App Bundle) are written in-house. A missing platform service answers `Unsupported` instead of pretending to work. |
| **Accessible and international** | Native accessibility through AccessKit on desktop and a DOM mirror in the browser; IME, right-to-left layout, text at 200%, six built-in locales (en-US, pt-BR, es-ES, de-DE, fr-FR, ja-JP). |
| **Free for any use** | MIT OR Apache-2.0, including closed-source apps and app stores. |

## Quick start

```toml
[dependencies]
iron-engine-ui = "0.6"
```

```rust
use iron_engine_ui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The text exposes its Signal; the button writes to it and the host redraws on its own.
    let status = Md3Text::new("Counter: 0");
    let label = status.signal();
    let count = Signal::new(0u32);

    let form = FlexContainer::col()
        .with_child(Md3TextField::new("User name"))
        .with_child(Md3Switch::new(true))
        .with_child(
            Md3Button::new("Increment", ButtonVariant::Filled).with_on_click(move || {
                count.update(|c| *c += 1);
                label.set(format!("Counter: {}", count.get()));
            }),
        )
        .with_child(status);

    WinitApp::new("My MD3 app", 800, 600)
        .with_root(Md3ScrollView::new(form))
        .run()
}
```

This is [`readme_quickstart.rs`](crates/iron-engine-ui/examples/readme_quickstart.rs), compiled by the test suite. A docking workspace is in [`readme_docking.rs`](crates/iron-engine-ui/examples/readme_docking.rs). From a clone of this repository:

```powershell
cargo run --release -p iron-engine-ui --example readme_quickstart
```

To see every component on your own machine, without cloning anything:

```powershell
cargo install iron-gallery --locked
iron-gallery
```

The gallery shows every component live, with a command palette (Ctrl+K) and settings for text size, density, contrast, font and motion. See [examples/iron-gallery/README.md](examples/iron-gallery/README.md), also for the web version, or open the [live gallery](https://lsilv4souz4.github.io/iron-engine-ui/) in the browser.

**Features of `iron-engine-ui`:** the default turns on the native host, `native-accessibility`, `font-geist`, `font-roboto`, `image-png`, docking and the data and media components. `charts` and `symbols-outlined` / `symbols-rounded` / `symbols-sharp` (Material Symbols fonts) are optional. `--no-default-features` gives the minimal build. Full API guide, contracts and limits: [crates/iron-engine-ui/README.md](crates/iron-engine-ui/README.md) and [docs.rs](https://docs.rs/iron-engine-ui).

## Built-in MCP: agents and tests drive the real app

An app can run a [Model Context Protocol](https://modelcontextprotocol.io) server inside itself (crate [`iron-mcp`](crates/iron-mcp/README.md), feature `mcp`). It talks over stdio, loopback HTTP or, in the browser, a JS function.

- **Reads the app as it is:** accessibility tree with stable ids, theme tokens, current page, telemetry and window captures.
- **Acts like a user:** focus, click, type, key chords, scroll, select, navigate; finds nodes by id, label or role.
- **Finds what is wrong:** `diagnose` lists each problem with its evidence and the place in the source: something stuck, a screen that shows old content, memory that keeps growing, work that ignores a cancel. `read_metrics` uses OpenTelemetry names.
- **Reproduces it:** the named state of the app and its navigation can be saved, compared and restored.
- **Shares the app safely:** a call decided on a screen that has changed since is refused, with nothing done.
- **Waits for frames, not timers:** `wait_for` answers after the next settled frame, so scripts need no sleeps.
- **One server for production and tests:** end-user automation in a shipped app; screenshot baselines, assertions, environment changes (theme, locale, direction, motion) and fault reports in a development build.
- **Secure:** enabled only by the app's security profile; per-session token, scopes (read, interact, environment, debug, capture), rate limit, session expiry, masked passwords and an audit log of every call and refusal.

A test script reads like what a person does:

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

```powershell
cargo run --release -p iron-engine-cli -- test examples/iron-gallery/scripts --launch target/release/iron-gallery.exe --platform desktop
```

## Platforms

| Platform | Status |
|---|---|
| Windows | Tested: unit, GPU and end-to-end scripts |
| Android | Tested: gallery package and scripts through `adb` |
| Browser (wasm32 + WebGPU) | Compiles; the gallery runs in Chrome and Edge |
| Linux, macOS, iOS | Platform code compiles; not run yet |

<details>
<summary><b>Status by feature</b></summary>

"Test" means an automated test passes. "Native acceptance" means a check in a real window by a person; no automated test replaces that column.

| Feature | Implemented | Test | Native acceptance |
|---|---|---|---|
| MD3 components, more than 140 | Yes, partial catalog of M3 Expressive | Yes | Pending |
| Fields: text, area, number, mask, password, OTP, rating, sliders, chips, autocomplete, select; validation by function and async | Yes | Yes | Pending |
| Date and time: pickers, wheels, fields, limits, 12 calendar systems | Yes | Yes | Pending |
| Containment, overlays, menus and command palette | Yes | Yes | Pending |
| Data: virtual list and grid, data grid (sorting, filters, editing, grouping, CSV/XLSX), lazy tree, treegrid | Yes | Yes | Pending |
| Media and charts (`md3-charts`, feature `charts`) | Yes | Yes | Pending |
| Flexbox/Grid layout, density and text at 200% | Yes | Yes | Pending |
| Spring motion, animated transforms, materials with blur | Yes | Yes | Pending |
| Visual effects: adaptive glass, progressive blur, mesh gradients, particles, vector animation, perspective, screen transitions, WGSL effects (wgpu only) | Yes | Yes | Pending |
| Docking: splits, tabs, floating, persistence; between native windows on Windows | Yes | Yes | Pending |
| Accessibility (AccessKit on desktop; DOM mirror in the browser) | Partial | Yes | Pending |
| IME and international text | Partial | Yes | Pending |
| Reactivity, idle without redraw, conductor, per-run telemetry | Yes | Yes | Pending |

</details>

## Architecture

The facade `iron-engine-ui` re-exports everything an app needs through `iron_engine_ui::prelude`. The core crates have no GPU and no window and compile to `wasm32`.

<details>
<summary><b>Crate map</b></summary>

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
        GD3D["iron-gpu-d3d11<br/>(Direct3D 11, the automatic choice on Windows)"]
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

Tools, outside the library: `iron` (command line: `iron test`, `iron serve`, `iron bundle`, `iron icons`), `iron-dev` (live preview), `iron-guide` (user guide site) and `iron-export` (MSIX and Android App Bundle, in pure Rust).

Main dependencies: winit 0.30 (our modified copy, `iron-engine-winit`), wgpu 30, swash, fontdb and accesskit (optional). Layout is our own engine (`iron-layout`).

</details>

## Verification

```powershell
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
```

The GPU replay suites need a graphics adapter (WARP works on Windows). The full battery for Windows and Android runs with `sh tools/battery.sh`.

## Feedback

Bug reports and suggestions are welcome as issues. The project does not accept code contributions; pull requests are turned off. See [CONTRIBUTING.md](CONTRIBUTING.md), and report security problems privately as described in [SECURITY.md](SECURITY.md). You can support the work through [GitHub Sponsors](https://github.com/sponsors/lsilv4souz4); a sponsorship carries no promised rewards or commitments.

## License

Dual license, at your option: [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), for any use, including closed-source applications and app stores. Third-party notices are in [NOTICE.md](NOTICE.md). The Material Symbols fonts (optional features) are Apache 2.0 from Google; provenance in [crates/md3-icons/assets/material-symbols/provenance.json](crates/md3-icons/assets/material-symbols/provenance.json).
