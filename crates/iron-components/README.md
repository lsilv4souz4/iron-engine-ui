# iron-components

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-controls` (basic controls and the widget kit), `iron-components-data` (data, docking UI and virtual widgets), `iron-components-document` (document, code, rich-text and chat widgets), `iron-text` (rich text and syntax highlighting re-exports), `iron-engine-core` (widget trait, layout, scene, events, docking model), `iron-platform` (platform contracts), `iron-platform-detect` (current platform services) and `md3-icons` (colors, tokens, springs, symbols), `iron-security` (security policies, optional: feature `security`).

Material Design 3 components of Iron Engine UI, the platform services they use
and, behind the `docking` feature, the docking interface.

- `widgets`: buttons, text fields, selection, menus, navigation, sheets,
  pickers, lists, carousel, tooltips, snackbars and the layout containers.
  Each widget implements the `Widget` trait of `iron-engine-core` and only describes
  geometry, neutral painting (`iron_engine_core::scene`), semantics and events.
- `services`: `ClipboardService`, `FileDialogService` and `OpenUrlService` over
  the `iron-platform` contracts. No `cfg(target_os)`.
- `docking` (feature `docking`): `DockWorkspaceView`, `DockTabGroup`,
  `DockSplitView`, `PanelRegistry`, dragging between native windows and the
  asynchronous layout persistence. The pure model lives in `iron_engine_core::docking`.

## Features

| Feature | Default | What it enables |
|---|---|---|
| `docking` | yes | the `docking` module and `iron-engine-core/docking-persistence` (serde snapshot) |
| `persistence-fs` | yes | `FileWorkspaceStorage` (the only code that uses `std::fs`) |

Without `docking` the crate builds only the widgets and the services. No widget
depends on the docking module (a boundary test checks this).

## Boundary

It depends on `iron-engine-core`, `md3-design`, `iron-engine-runtime`,
`iron-platform`, `iron-platform-detect`, `md3-*` and
`raw-window-handle` (only for `FileDialogOptions::with_owner`). It does **not**
depend on `wgpu`, `winit`, `accesskit` or the hosts; `tests/boundary.rs` fails if
that changes. It compiles for `wasm32-unknown-unknown`.

Whoever uses the engine normally imports through `iron_engine_ui::widgets`,
`::docking` and `::services`, which re-export this crate at the same paths as
before.

No `#![warn(missing_docs)]`: the inherited surface still has many undocumented
items.
