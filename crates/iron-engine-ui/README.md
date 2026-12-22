# iron-engine-ui

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget tree, layout, scene), `iron-components` (component library), `iron-host-winit` (native window host), `iron-gpu-wgpu` (GPU renderer), `iron-platform` (platform contracts), `iron-platform-detect` (current platform services), `iron-video` (Android video frames), `md3-icons` (Material Symbols), `md3-charts` (charts, optional: feature `charts`), `iron-scene3d` (3D scenes, optional: feature `scene3d`), `iron-webview` (web views, optional: feature `webview`), `iron-mcp` (MCP server, optional: feature `mcp`).

Native, GPU-rendered Material Design 3 interfaces in pure Rust: more than 140 components, one theme for the whole app with four visual profiles to choose or mix, screens that load when needed, adaptive glass and motion effects, docking, native accessibility, and an optional MCP server (feature `mcp`) so AI agents and tests drive the real app. Tested on Windows and Android; runs in Chrome and Edge through WebAssembly and WebGPU. See it running in the browser: [live gallery](https://lsilv4souz4.github.io/iron-engine-ui/) (needs WebGPU: a recent Chrome or Edge), or install it: `cargo install iron-gallery --locked`.

```rust,no_run
use iron_engine_ui::prelude::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let result = Md3Text::new("Ready");
    let text = result.signal();
    let page = FlexContainer::col()
        .with_child(Md3Button::new("Run", ButtonVariant::Filled)
            .with_on_click(move || text.set("Done".to_owned())))
        .with_child(result);
    WinitApp::new("My app", 900, 700)
        .with_root(Md3ScrollView::new(page)).run()
}
```

## Retained layout

The layout tree is not rebuilt every frame. Nothing changes for the application: hover, focus, color and visual state do not resolve layout; changing a text rebuilds only its branch; scrolling rebuilds nothing.

```rust
use iron_engine_ui::prelude::*;

let linhas: Vec<Signal<String>> = (0..100).map(|i| Signal::new(format!("value {i}"))).collect();
let mut form = FlexContainer::col();
for (i, valor) in linhas.iter().enumerate() {
    form.add_child(
        FlexContainer::row()
            .with_child(Md3Text::new(format!("Field {i}")))
            .with_child(Md3Text::new(*valor)),
    );
}
// linhas[57].set("other text".into()): the Bind marks only that Md3Text; the form
// rebuilds its node and the layout engine recomputes the leaf, row and column, not the 301 nodes.
# drop(form);
```

Counters (`WorkCounters::layout` on the host, `LayoutEngine::stats()` directly): `solves`, `nodes_laid_out` (dirty nodes at the start of the solve), `measure_evals`, `nodes_synced` (nodes requested from widgets), `subtrees_reused` / `nodes_skipped` (skipped subtrees), `nodes_painted`.

### Migration for custom widget authors

Your widget keeps compiling and working without changes: every `layout` is called on every pass and nodes are reused by position. To take advantage of retention:

1. **Always create nodes in the same order** and change the style of an already created node with `engine.node_style(node)` + `engine.set_style(node, style)`. For standalone nodes use `engine.new_leaf_node(style)` and `engine.new_container_node(style, &children)`; they are retained between passes like the others (there is no direct access to the tree any more).
2. **Replace `create_height_measured_node` with `create_keyed_height_node`** when the height depends on little data: `let key = layout_key(&(&self.title, self.open));` and pass a closure that is only built when the key changes. Everything the closure captures (except `UiMetrics`) goes into the key.
3. **Purely visual scrolling or offset**: implement `child_paint_offset()` instead of changing a margin; if your widget wraps another and forwards `children()`, also forward `child_paint_offset()`.
4. **Retained layout (optional)**: keep a `DirtyFlags` in the widget, return it from `dirty_flags()`, return `true` from `retained_layout()`, implement `layout_clean()` (marks `LAYOUT` clean and children clean) and, in `layout`, try `LayoutMemo::recall(&self.memo, engine, ctx, &self.style, key)` before creating nodes and `LayoutMemo::record(..)` afterwards (see `Md3Text` and `FlexContainer`). Every mutation that affects layout (setter, `Bind`, signal subscription, event) must call `self.flags.mark(Dirty::LAYOUT)`; for a `Bind`, `bind.marking(flags.clone(), Dirty::LAYOUT | Dirty::TEXT)`. Visual-only changes mark `Dirty::PAINT`. The contract is what allows a subtree to be skipped: if a mark is missing, the widget keeps the old layout.
5. Mutations from outside, after mounting, must go through `downcast_mut::<T>()` (which marks the widget) or call `widget.mark_dirty(Dirty::LAYOUT)`.

These honor the contract: `FlexContainer`, `Md3Text`, `Md3Button`, `Md3IconButton`, `Md3Switch`, `Md3Checkbox`, `Md3RadioButton`, `Md3Icon`, `Md3Badge` and `Md3Card`. The others are not migrated yet (they are rebuilt on every pass, but their nodes are retained): among them text fields, chips, tabs, lists, menus, navigation, scrolling, sliders and `Md3Divider` (which is `Copy` and cannot store marks). A container with a descendant outside the contract is not skipped, and the layout engine still re-evaluates only the dirty nodes.

## Zero work on a static screen and retained paint

Nothing changes for the application, only the cost: without events nothing runs; moving the mouse over content that does not react costs the hit-test (no `tick` traversal, no layout, no paint, no GPU submission); a hover that changes marks only the two widgets involved; and, when the whole tree honors the contract, a hover frame runs no layout and paints only the dirty widget (the others copy what they drew).

On the host (`WinitApp`), which does this by itself:

- `tick` only runs after a handled event, a wake-up/job or a global change (reduced motion, theme), and stops when no widget animates (`WorkCounters::host_ticks`, `widget_ticks`, `widget_ticks_skipped`).
- A frame with a retained, clean tree runs no layout (`layout_reused`); a frame in which nothing was marked does not even walk the tree (`PaintStats::frames_skipped`).
- Each window has its own paint cache; `WinitApp::with_retained_paint(false)` turns it off.
- For tests without a window: `pointer_moved(point)`, `pointer_button(pressed, button)`, `step_frame_with_now`, `build_main_scene(width, height)`, `frame_commands()` and `widget_rect(id)` run the same path as events and `RedrawRequested` before the GPU.

### What a widget author does

```rust
use iron_engine_ui::{prelude::gpu::GpuPrimitiveInstance, prelude::*, retained_leaf};
use iron_engine_ui::{css::{flexbox::FlexDivStyle, values::CssContext}, layout::LayoutEngine};
use std::sync::Arc;

/// A retained label: draws the text `rotulo` and only changes through `set_rotulo`.
#[derive(Debug)]
struct Etiqueta {
    id: WidgetId,
    retained: Retained,
    rotulo: Arc<str>,
}

impl Etiqueta {
    fn new(rotulo: &str) -> Self {
        Self { id: WidgetId::next(), retained: Retained::new(), rotulo: rotulo.into() }
    }
    fn set_rotulo(&mut self, rotulo: &str) {
        self.rotulo = rotulo.into();
        // The size (layout) and the drawing (paint) changed: mark both.
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }
}

impl Widget for Etiqueta {
    // dirty_flags, retained_layout, layout_clean and tick_idle.
    retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> iron_engine_ui::layout::NodeId {
        let estilo = FlexDivStyle::row();
        // Did nothing the layout reads change? Return the node from the previous pass.
        let chave = iron_engine_ui::layout::layout_key(&self.rotulo.as_ref());
        if let Some(no) = self.retained.recall(engine, ctx, &estilo, chave) {
            return no;
        }
        let inicio = engine.slot_cursor();
        let no = engine
            .create_flex_node(&estilo, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, inicio, no, ctx, &estilo, chave)
    }

    fn render(&self, _: LayoutRect, _: LayoutRect, _: &ThemeManager, _: &mut Vec<GpuPrimitiveInstance>) {}

    fn render_text(&self, rect: LayoutRect, clip: LayoutRect, _: &ThemeManager, out: &mut Vec<TextDrawCommand>) {
        // `&Arc<str>`: only a reference count per frame, no allocation.
        out.push(TextDrawCommand::text(&self.rotulo, rect.x, rect.y + 14.0, 14, [0.0, 0.0, 0.0, 1.0], clip.to_array()));
    }
}
# let _ = Etiqueta::new("ok");
```

Contract rules, in order of importance:

1. **Mark in every `&mut self` that changes what `layout`, `render`, `render_text` or `tick` read**: setters, `toggle`, event handlers that return `Handled`/`Consumed` (dispatch marks `PAINT` by itself, but only marks `LAYOUT` if you do), reactive properties via `bind.marking(self.retained.handle(), Dirty::PAINT)`. A mutation through `downcast_mut` already counts as "everything changed".
2. **A `tick` that animates must return `true` while there are frames to request** and may mark `Dirty::PAINT` in its own body (`tick_child` also marks after each `tick`). Do not start an animation without marking: an idle widget is not visited.
3. **`layout` must not change what `render` draws** without marking `PAINT`; and it depends only on the state, the `ctx` and the `style` (the rest goes into the `key`).
4. **Call `set_reduced_motion` only when the value changes** inside `layout` (keep the last value), or it will mark the widget on every pass.
5. Containers: `RetainedContainer` + `retained_container!(field, children)`; in `layout`, `if self.retained.clean(&self.children) { if let Some(n) = self.retained.recall(..) { return n } }` (see `Md3Card`). A widget that returns `false` from `Widget::paints_self` (it only arranges children) is not repainted on every `tick`.
6. A widget outside the contract stays correct: it is traversed and painted as before, and it prevents its ancestors from being skipped. `Copy` types and a shared `Rc` cannot store marks; do not migrate those.

## Reactivity with automatic tracking

A graph signal is a `Copy` handle. Whoever reads the value inside a widget, a `Computed` or an `Effect` joins the dependents list by itself; writing an equal value does nothing. There is no `Rc<RefCell>` and no dirty flag:

```rust
use iron_engine_ui::prelude::*;

let owner = Owner::new(); // page owner: drops the signals when the page goes away
let clicks = owner.run(|| Signal::new(0_u32));
let label = Prop::derived(move || format!("Clicks: {}", clicks.get()));
let page = FlexContainer::col()
    .with_child(Md3Text::new(label))
    .with_child(
        Md3Button::new("Click", ButtonVariant::Filled)
            .with_on_click(move || clicks.update(|n| *n += 1)),
    );
// WinitApp::new("Counter", 400, 300).with_root(page).run() opens the window.
# drop((owner, page));
```

- **`Prop<T>`** is what constructors accept (`impl Into<Prop<T>>`) for text/label, disabled, selected/checked, value and progress: a value (`"Save"`, `true`, `0.5`), a `Signal<T>`, a `Computed<T>` or `Prop::derived(|| ...)`. The older calls (`Md3Button::new("Ok", ...)`, `.with_disabled(true)`) still compile.
- **Who wakes whom.** Every dynamic property of a widget has a `Bind` with its own `Scope`. When the source really changes, the `Bind` stores the new value and calls the host notifier that the widget received in `set_wakeup_notifier`; the host redraws only that widget's window and the widget applies the value on the next `tick`/`layout`. Other widgets are not touched. Dropping the widget drops the `Bind` and the effect goes away.
- **Two directions.** `Md3Switch`, `Md3Checkbox` (`new(Signal<CheckState>)`), `Md3RadioButton`, `Md3Slider` and `Md3TextField::with_value(Signal<String>)` write back to the signal when the user changes the value. `Computed` and `Prop::derived` are read-only.
- **Batch and glitch.** `batch(|| { a.set(..); b.set(..) })` wakes once; a diamond-shaped `Computed` recomputes once and never shows an old/new pair.
- **Cycles.** A `Computed` that reads itself returns `None` on the inner read, and an effect that rewrites itself stops after `MAX_EFFECT_RERUNS` runs; both count in `graph::stats().cycles`.
- **Observers.** `DynamicView::new(key, build)` tracks what `key` reads, with no periodic polling. `StateObserver::for_signal(widget, signal, projection)` projects the widget state into a signal; `.with_dependencies(|| { ... })` redoes the projection when something it read changes.

### Signal API

There is a single `Signal<T>`. The old `create_signal`, `ReadSignal`, `WriteSignal`, `GraphSignal`, `reactive::Signal`, `Prop::Legacy`, `to_graph`, `from_graph` and `link_graph` no longer exist. Mapping from the old forms:

| Old form | Now |
|---|---|
| `create_signal(v)` returning `(read, write)` | `Signal::new(v)`; the same handle reads and writes |
| `GraphSignal::new(0)` | `Signal::new(0)` |
| `x.get().unwrap_or(0)` | `x.get()` (`try_get()` returns `Option`) |
| `Signal::new(0)` + `subscribe(...)` to update another widget | `Signal::new(0)`; the widget receives the signal or a `Prop::derived` |
| `dirty` flag in `Rc<RefCell<State>>` + `rebuild()` in `layout` | `Copy` signals + `Watch::new(|| read_the_signals())` and `if watch.take() { rebuild() }` |
| `text.signal().set(..)` in callbacks | `Md3Text::new(signal)` and `signal.set(..)` in the callback |
| a same-value write that must stay silent | `signal.set_if_changed(v)` (`set` always notifies) |
| `set_force(v)` | `set(v)` |
| `Prop::Legacy(s)` | `Prop::Signal(s)` |
| graph signal inside a legacy one (`to_graph`) | no longer needed: there is a single type |
| `RemoteSignal` | `signal.remote(&handle)` (the `RemoteSignal` carries only the key) |

Graph signals belong to the UI thread; workers use `RemoteSignal`.

## Features

Default: `native-host`, `native-accessibility`, both text families, `image-png`, `docking`, `components-data` and `components-media`.

- `native-host`: `window-host` and `wgpu` together: the window host (winit), the wgpu renderer and the video frames (`window`, `render`, `video`, `log` and the window parts of the prelude). Whoever only needs the widgets and the declarative screens (`iron-js`, a wasm module with no host of its own) turns it off and does not compile winit, wgpu or the Vulkan bridge. `scene3d` turns `native-host` on by itself; `native-accessibility`, `inspector` and `mcp` turn on `window-host`.
- `window-host` without `wgpu`, on Windows only: the windows are drawn with Direct3D 11 alone, and a small app goes from 15.3 to 9.5 MB on disk. It has no 3D, no GPU code of the app's own, no zero-copy video and no extended dynamic range. Every other system needs `wgpu`:

  ```toml
  iron-engine-ui = { version = "0.6", default-features = false, features = ["window-host", "native-accessibility", "font-geist", "font-roboto", "image-png"] }
  ```
- `vulkan`: Vulkan on Windows next to Direct3D 12, chosen with the environment variable `WGPU_BACKEND=vulkan`. Off by default (1.4 MB of executable); Linux and Android always have it.
- `native-accessibility`: AccessKit adapters for the winit host. It does not replace testing with screen readers.
- `symbols-outlined`, `symbols-rounded`, `symbols-sharp`: embed the Material Symbols fonts (10.7 MB, 15.2 MB and 8.9 MB). They are **optional**: turn on only the styles the app shows. The name catalog (`find_symbol`, `MATERIAL_SYMBOLS`) and the SVG icons work without them.
- Before offering a style, check `MaterialSymbolStyle::is_available()`. An icon of a disabled style is not drawn; `GlyphAtlas::unavailable_symbol_requests()` (in `TextRenderer::atlas`) counts those requests so the app can detect the forgotten feature.
- `default-features = false` gives the minimal consumer, without AccessKit and without fonts. The gallery turns on the three fonts explicitly.

### Icon fonts

The three fonts are not on by default. To get all of them:

```toml
[dependencies]
iron-engine-ui = { version = "0.6", features = ["symbols-outlined", "symbols-rounded", "symbols-sharp"] }
```

If the app also depends on `md3-icons` directly, its features follow the same rule.

## Public surface

The crate root does not re-export modules by glob. The supported API is:

- `iron_engine_ui::prelude::*` for applications;
- `iron_engine_ui::prelude::motion::*` for animation and gestures, and `prelude::gpu::*` for painting a custom widget and GPU recovery;
- the documented module paths (`widgets`, `core`, `layout`, `css`, `docking`, `render`, `text`, `services`, `window`, `js::events`) for custom widgets and hosts.

Items marked `#[doc(hidden)]` (in-memory web models of `js` and `html5`) are not used by the library and may be removed in a future version. The WGSL sources of the renderers are not public.

### `iron-engine-core` facade

Everything that needs no GPU, window or accesskit lives in the crate
[`iron-engine-core`](../iron-engine-core/README.md), which compiles to `wasm32-unknown-unknown`:
reactivity, coordinates, events, the `Widget` trait and tree, interaction, the
accessibility tree, layout, CSS, CPU text, the neutral scene, lifecycle, pacing,
recovery and a portable clock. This crate re-exports the content **at the same
paths** (`iron_engine_ui::core::...`, `::layout`, `::css`, `::text`, `::js`,
`::html5`, `::render::{Affine2, PaintCommand, GpuPrimitiveInstance, MaterialStyle}`,
`::window::{lifecycle, pacing, gestures, recovery}`, `::time`), so application
code does not change. The wgpu renderers, the winit host, the accesskit
bridge, the system services, the widgets and docking have also moved out (see the
next section).

Visible differences (all small):

- `MainContext::request_window_redraw`/`window_ids` and the `window` fields of the
  diagnostics use `core::HostWindowId(u64)` instead of `winit::window::WindowId`
  (`WindowId` converts from/to `u64`).
- `AccessibilityTree::to_accesskit` is now a method of the trait
  `core::native_accessibility::AccessKitExt` (import the trait).
- `recovery::GpuRecovery` and `lifecycle` use `iron_engine_ui::time::Instant` (the
  portable clock), not `std::time::Instant`; `pacing::next_animation_delay` is new.
- The per-platform font tables moved from `cfg!(target_os)` to data chosen by the
  installed `FontDiscovery`; `iron-engine-ui` turns on the system font scan, so
  desktop behavior is the same.

### Final facade: where each piece lives

`iron-engine-ui` is only the facade: the `prelude`, the `platform` bridge
(contracts of `iron-platform` plus `detect()`/`shared()`), `core::diagnostics`
(with `process_cpu_time`) and re-exports. The code is in four crates, and
**all the earlier public paths still work**; only whoever depends on a
specific crate (for example to avoid wgpu) uses the new destination.

| Old path (`iron_engine_ui::...`) | Crate | Note |
| --- | --- | --- |
| `widgets::*` | `iron-components` (`widgets`) | no wgpu, winit or accesskit |
| `services::*` | `iron-components` (`services`) | clipboard, dialogs, open URL |
| `docking::*` | `iron-components` (`docking`, feature `docking`) | the facade always turns on `docking` and `persistence-fs` |
| `docking::FileWorkspaceStorage` | `iron-components` (feature `persistence-fs`) | the only part using `std::fs` |
| `render::*` (pipelines, `MaterialComposer`, `OrderedRenderer`, `TextRenderer`, admission, memory, `os_budget`, `gpu_profile`) | `iron-gpu-wgpu` | depends on `iron-engine-core`, not on winit |
| `window::app::*` (`WinitApp`, `App`, `host_job`), `window::{web_bridge, GpuCompletionService}` | `iron-host-winit` | `app.rs` is split into `app/` |
| `window::{lifecycle, pacing, gestures, recovery}` | `iron-engine-core` (re-exported by `iron-host-winit`) | |
| `core::native_accessibility` (feature `native-accessibility`) | `iron-host-winit` | the facade feature forwards it |
| `log::*` | `iron-host-winit` | `set_log_sink` |
| `core::*`, `layout`, `css`, `text`, `js`, `html5`, `time` | `iron-engine-core` | |
| `design::*` | `md3-design` | |

Items that had to become `pub` (with `#[doc(hidden)]`) to cross the
host/components boundary: `NativePanelOrigin::release_reservation`. The other
host accesses used paths that were already public. The integration tests (`tests/`)
and the examples stay in this crate and use only the public API; the unit tests
moved with the code.

### `Widget` without docking

The `Widget` trait (in `core`) does not know about docking: `core` does not import `crate::docking` or `iron_docking`. These 18 methods are not on the trait: `active_tab_drag`, `take_pending_native_undock`, `take_pending_native_transfer`, `has_panel_affinity`, `redock_native_panel`, `try_redock_native_panel`, `try_close_native_panel`, `as_workspace`, `as_workspace_mut`, `find_workspace_mut`, `native_dock_target`, `native_docking_blocked`, `take_native_panel_content`, `replace_native_panel_content`, `as_tab_group`, `as_tab_group_mut`, `as_split_view` and `as_split_view_mut`. The alias `core::widget::PendingNativeUndock` is now `docking::PendingNativeUndock`, and `impl From<iron_engine_core::docking::InvariantError> for UiError` lives in `iron-engine-core` (`iron_engine_core::core::error`), because of the orphan rule: `UiError` belongs to `iron-engine-core`.

Instead, the trait has generic introspection:

- `WidgetAny::as_any` / `as_any_mut` (a supertrait implemented automatically for every `Widget + 'static`) and, on `dyn Widget`, `downcast_ref::<T>()`, `downcast_mut::<T>()` and `is::<T>()`;
- `visit_children` (semantic children; default `semantic_children`) and `visit_children_mut` (all owned children, including hidden ones; default `children_mut`). Transparent wrappers such as `StateObserver` deliver the inner widget; `DockWorkspaceView` includes the MDI windows; `Md3Modal` includes base and content;
- `has_open_popup` (a menu, list or popup is open; replaces the overrides of `native_docking_blocked` in `Md3Select`, `Md3MenuButton` and `DockTabGroup`);
- `last_paint_transform` (matrix of the last paint; `Md3Transform` exposes it and spatial queries outside the frame map the point through the inverse).

Docking is a capability of the component layer, in `iron_engine_ui::docking`:

- trait `DockingHost` (implemented by `DockWorkspaceView` and `NativePanelFrame`): `workspace`, `workspace_mut`, `take_native_panel_content`, `replace_native_panel_content`;
- `as_docking_host(_mut)` (the widget itself), `find_docking_host(_mut)` (first docking point in pre-order), `find_workspace(_mut)(root, id)`;
- in `docking::host`, the tree operations: `active_tab_drag`, `native_docking_blocked`, `native_dock_target`, `take_pending_native_undock`, `take_pending_native_transfer`, `has_panel_affinity`, `redock_native_panel`, `try_redock_native_panel`, `try_close_native_panel`;
- `DockWorkspaceView` keeps `native_dock_target`, `take_pending_native_undock`, `take_pending_native_transfer`, `has_panel_affinity`, `redock_native_panel`, `try_redock_native_panel` and `try_close_native_panel` as its own methods.

| Old form | Now |
|---|---|
| `widget.as_workspace()` | `widget.downcast_ref::<DockWorkspaceView>()` (only the widget itself) or `docking::find_docking_host(widget).and_then(\|h\| h.workspace())` (crosses wrappers) |
| `widget.as_tab_group_mut()` / `as_split_view()` | `widget.downcast_mut::<DockTabGroup>()` / `downcast_ref::<DockSplitView>()` |
| `root.find_workspace_mut(id)` | `docking::find_workspace_mut(root, id)` |
| `root.take_pending_native_transfer()` | `docking::host::take_pending_native_transfer(root)` |
| `root.try_redock_native_panel(p, t, w)` | `docking::host::try_redock_native_panel(root, p, t, w)` |
| `root.native_docking_blocked()` | `docking::host::native_docking_blocked(root)` |
| `root.take_native_panel_content()` | `docking::find_docking_host_mut(root).and_then(\|h\| h.take_native_panel_content())` |
| override `native_docking_blocked` | override `has_open_popup` |
| override `native_dock_target` to transform the point | override `last_paint_transform` |
| override `find_workspace_mut` for children outside `children_mut` | override `visit_children_mut` |
| forward the docking methods in a wrapper | override `visit_children`/`visit_children_mut` delivering the inner widget |

Cost: each operation is still one depth-first walk per call, like the old recursive trait methods; the per-node type test is a `TypeId` comparison. No operation that was O(1) became a walk, so there is no cache. Custom widgets that implemented the docking protocol (other than `DockWorkspaceView`/`NativePanelFrame`) are no longer recognized as docking points: the set is closed in the docking layer.

### IronDesign

Theme, metrics and shape live in the crate [`md3-design`](../md3-design/README.md), re-exported as `iron_engine_ui::design`. The older paths still work, so no code needs to change:

| Old path (still valid) | Where it lives |
|---|---|
| `core::theme::{ThemeManager, SystemUiPreferences}` | `md3_design::theme` |
| `core::metrics::{UiMetrics, UiDensity}` | `md3_design::metrics` |
| `render::CornerGeometry` / `render::shape::CornerGeometry` | `md3_design::shape` |
| `md3_color`, `md3_tokens`, `md3_motion`, `md3_icons` | also at `design::color`, `design::tokens`, `design::motion`, `design::icons` |

Details:

- `DesignConfig` gathers in a single value the seed color, variant, contrast, light/dark, density, text scale, shape family, typography, motion (Standard/Expressive), reduced motion and reduced transparency, and the component measurements. `ThemeManager::from_config(config)` resolves everything; `theme.tokens()` returns the typed `DesignTokens`; `WinitApp::with_theme(theme)` hands it to the window. `DesignConfig`, `DesignTokens` and `ComponentMetrics` are in the `prelude`.
- `ComponentMetrics` replaces the loose constants: touch target (icon button, radio, segmented button, toggle, slider, snackbar), menu (item height, minimum width, vertical margin), tooltip, internal window (title bar, resize handle), docking (tab bar, close button, splitter, minimum pane, drop edge), tabs and snackbar. Widgets read the values through `UiMetrics::components()`, which `render_widget_tree` receives from the theme together with density and text scale.
- The public constants `MENU_ITEM_HEIGHT_DP`, `MENU_MIN_WIDTH_DP`, `MENU_PADDING_VERTICAL_DP`, `Md3InternalWindow::TITLEBAR_HEIGHT`, `MIN_TOUCH_TARGET_DP`, `SCROLLABLE_TAB_MIN_WIDTH`, `TAB_BAR_HEIGHT_DP`, `TAB_MIN_WIDTH_DP`, `TAB_MAX_WIDTH_DP`, `CLOSE_BTN_SIZE_DP`, `DEFAULT_SPLITTER_SIZE_DP`, `MIN_PANE_SIZE_DP` and `OUTER_EDGE_THRESHOLD_DP` still exist and equal `ComponentMetrics::MATERIAL3`: they are the default, not the value resolved by the theme.
- `ThemeManager::set_ui_metrics` adopts only text scale and density; component measurements come from the configuration (`set_component_metrics` or `DesignConfig::with_components`).
- `CssVarRegistry::from_design_tokens(theme.tokens())` and `sync_design_tokens` build the CSS module registry from `DesignTokens::to_css_vars()`; `CssVarRegistry::default()` uses the baseline tokens. `sync_md3_scheme` remains, for whoever only has a `DynamicScheme`.
- No file in `widgets` imports `md3_tokens` directly: types such as `CornerRadius4`, `Elevation` and `StateLayerOpacity` come from `crate::design::tokens`.

The default values are the old constants. `tests/revision_8_design.rs` proves that changing touch target, measurements, density or shape family in the `DesignConfig` changes all these components. Limits: `DockSplitView::new` and the drag edge zone use the default because they do not receive the theme; internal constants of radio, slider and segmented button still live in the widgets.

## Constructor conventions

The rule the widgets follow today:

- `with_*` consumes `self` and returns `Self` (chainable at construction). Those that take `impl Into<Prop<T>>` accept a fixed value, a `Signal` or a `Computed`; the others take only the value.
- `set_*` changes an already built widget (`&mut self`) silently: it does not call callbacks. It is the path for programmatic selection (`set_selected`, `set_selected_indices`, `set_selected_index`).
- `with_on_*` registers a callback; the suffix names the event.

Known inconsistencies, kept on purpose (renaming about 25 public constructors would be an API break nobody asked for):

- Choice callback: `with_on_select` (FAB menu, radio), `with_on_selected` (menu button, navigation bar, drawer and rail, tabs), `with_on_change` for every value change (button group, checkbox, filter chip, fields, list, radio group, segmented button, slider, switch, toggle button, toggleable icon button), `with_on_activate` (selectable tile), `with_on_toggle(Fn(usize, bool))` (floating toolbar, toolbar) and `with_on_click` (buttons, list items).
- State change: `with_on_expanded_change` (FAB menu, rail, search), `with_on_state_change` (sheets), `with_on_menu_toggle` (button group), `with_on_month_change` and `with_on_range_change` (range picker), `with_on_date_selected` and `with_on_time_selected` (pickers), `with_on_color_changed` (color picker, the only one in the past tense).
- `with_selected` means different things: `bool` or `Prop<bool>` (buttons, radio, toggle), an index (`usize`) in navigation and tabs, `Prop<Option<usize>>` in the select. The indices of a multiple selection have one builder, `with_selected_indices(impl Into<Prop<Vec<usize>>>)` (two-way with a writable signal), in the select, segmented button, button group and list.
- `with_disabled` accepts `impl Into<Prop<bool>>` in buttons, fields, radio, slider and `selection` controls; in the other components (most of the Expressive ones) it accepts only `bool`, because the field is a plain `bool` with no reactive binding.


## Contracts

Widgets and callbacks belong to the UI thread. For outside work, post to the main queue with `WinitApp::main_handle()` and `MainHandle::post`; layout/prepare_layout/factories must not block on I/O. Layout/input use dp; physical scale is applied at the rendering boundary. Stabilization is limited to 16 internal computations before painting; it is not a single-pass solver. `LayoutEngine::embedded` identifies failures of embedded viewports.

`Md3Modal` and `ModalController` offer real overlay content, Tab scope and return to a valid trigger. `Md3MenuButton` offers an anchored menu, scrolling and keyboard. `DockPersistenceController` runs storage outside layout. Restore creates missing panels only with the explicit policy `set_recreate_missing_on_restore(true)` and registered factories; borrowed panels are never duplicated.

Fonts can be configured on the UI thread with `TextLayout::set_primary_font` and `add_fallback_font`. Runs carry the face used by measurement through to rasterization. Fallback depends on the application/system fonts; `missing_glyphs` allows diagnosing absence. This does not deliver full bidirectional editing. Embedded fonts, color emoji and word wrapping are covered in [Text](#text).

### Text

- **Word wrapping.** `wrap_lines` breaks at spaces (which hang at the end of the line and do not count toward the width), after hyphens followed by a letter, ZWSP and soft hyphen, and between CJK ideographs/kana/Hangul/emoji (without breaking before closing punctuation). NBSP, NNBSP, figure space and word joiner stick. Only a word wider than the line is split, always at a grapheme boundary. `\n`, `\r\n` and `\r` are mandatory breaks; the `\r` does not enter the line. Each paragraph is shaped once (linear cost); previously each candidate was reshaped (O(n^2)) and broke in the middle of a word. In-house implementation, no new dependency.
- **Shared lines.** `wrap_line_ranges(text, size, width) -> Arc<[Range<usize>]>` returns the lines from the cache without copying text; `wrap_line_count` serves measurement. `wrap_lines` still returns `Vec<String>` (allocates per call). Taffy and `Md3Text` use the copy-free versions. `TextDrawCommand::text` is still `String` in this version.
- **System and embedded fonts.** The system font database is loaded once per process and the bytes of each file are shared through `Arc` (before: a database and a copy per atlas/thread). Order of the primary face: platform families (Windows: Segoe UI, Roboto, Arial; macOS: SF Pro/Helvetica Neue; Linux: Roboto, Noto Sans, Cantarell, Ubuntu, DejaVu Sans, Liberation Sans), generic sans-serif, fonts registered with `text::register_embedded_font(bytes, index)` in registration order and, last, any system face that covers basic Latin (symbol faces do not become primary). With system fonts present the primary does not change. With no font at all, `TextLayout::has_font()`/`GlyphAtlas::has_primary_font()` return `false` and `cache_stats().shaped_without_font` counts texts measured as zero. `GlyphAtlas::with_font_config(size, FontSourceConfig { system_fonts, registered_embedded_fonts, embedded })` builds an atlas without system fonts (web, minimal Linux, tests). The repository does not embed Roboto/Noto: the app registers its own bytes (`include_bytes!`).
- **Fallback.** Primary, then app/embedded fonts, then a per-platform list of families and last the whole database, scanned at most once per codepoint per process (positive and negative results are remembered).
- **Emoji.** VS16 (U+FE0F), ZWJ sequences, keycaps, flags and pictographs from the emoji blocks prefer color faces (COLR/CBDT/sbix); VS15 prefers a text face. COLR v0 layers and color bitmaps go to an RGBA page (`COLOR_PAGE_SIZE`^2 = 1024^2, created on demand, 4 MiB) and keep their own colors; the text alpha still applies. Color instances carry `u + COLOR_GLYPH_U_OFFSET` in `uv_bounds`. COLR v1 is not supported by swash 0.2.
- **Fractional DPI.** Glyphs, Material Symbols and SVG icons are rasterized at the exact physical size (`size x scale`, without rounding up) and the cache uses 1/64 px fixed point; the glyph origin is aligned to the physical pixel. Methods: `get_or_rasterize_shaped_px`, `get_or_rasterize_symbol_px`, `get_or_rasterize_icon_px`.
- **Full atlas.** Running out of space no longer discards silently: `GlyphAtlas::stats()` (`AtlasStats { dropped_glyphs, overflow_events, resets }`) counts, `overflowed()` flags and the next `prepare_scene` resets. `TextRenderer::queue_commands(&[TextDrawCommand])` repacks the whole frame once when the atlas fills during queueing; the `OrderedRenderer` does the same for the whole scene. `CompositionStats` has `glyph_atlas_resets` and `glyph_atlas_dropped`. Upload of 2048-atlas rows comes straight from the pixels, with no intermediate vector.
- **Stable FontRef.** Each face stores the swash offset and `CacheKey`, so the shaping and scaling caches hit across runs and glyphs; the same holds for the Material Symbols fonts. `ShapedFont::font_ref()`, `data()`, `index()` and `is_color()` are public.
- **Legacy API.** `GlyphAtlas::measure_text`, `measure_cluster` and `truncate_with_ellipsis` use real shaping (the same result as `TextLayout`), with no hash cache. `TextLayout::selection_spans` uses the grapheme boundaries stored in the layout and ignores the text it receives. `TextLayout::set_cache_entry_limits(shapes, wraps)` adjusts the count limits (exposed in `max_entries`/`max_wrap_entries`).

The examples `picker_toolbox`, `menu_progress_toolbox`, `motion_layout_toolbox`, `docking_layout_toolbox` and `response_probe` are independent consumers. The last one measures CPU, not physical presentation.

On Windows, panels detached by `WinitApp` get a "Drag to dock" handle. Drag that handle to a visible workspace of the main window or of another secondary window, check the preview and drop. Escape/loss of capture cancel; the content only changes owner on a valid drop. The system title bar still moves the window. The `native_docking_toolbox` example composes two workspaces without implementing local widgets or events. `spawn_native_panel_transfer` serves hosts that assemble a transfer explicitly; failures return to the mounted owner or stay in the recovery queue. The Windows query lives in the `iron-platform-windows` crate; the UI keeps `forbid(unsafe_code)`. The gesture is not validated on Linux/macOS.

## Work off the UI thread

Only the UI thread touches widgets and signals. Other threads ask it, through the host's `MainHandle`, to do something. The piece comes from the crate [`iron-engine-runtime` (`conductor`)](../iron-engine-runtime/README.md) and is integrated into `WinitApp`:

- The host has a `MainConductor`. Each posted job wakes the event loop; wake-ups in a burst become **one** user event. The host drains at most 64 jobs or 2 ms at a time (`max_tasks_per_cycle` adjusts the number), including the jobs that jobs post themselves, and requests **one** redraw per window at the end of a drain that changed something. A nested drain (a job that calls `drain_pending_tasks`) does nothing.
- Two queues: `handle.post_with(Priority::Urgent, job)` for what originates from the user and arrives from another thread; `post`/`ask` stay in the normal queue. The hosts already post as urgent the accessibility actions (AccessKit and DOM mirror), IME text, paste and web keys, and the probe's cursor movements; progress, `RemoteSignal`, telemetry and persistence replies stay in the normal one. Each drain runs all urgent jobs in the queue before the timers and the normal ones; each queue has its own 4096 slots, so a flood of progress never makes input be refused.
- The job receives `&mut dyn MainContext`, not the whole host: `request_redraw`, `request_window_redraw`, `window_ids`, `request_exit`, `theme`, `set_ui_metrics` and `main_handle`. The `HeadlessHost` implements the same trait for tests without a window or GPU.
- `Signal::remote(&handle)` returns a `RemoteSignal<T>` (`Send + Clone`). The worker calls `set` or `update`; the value is applied on the UI thread. A thousand writes between two frames cost one job. `graph::Signal` has the same method.
- Cancellation: `remote_scoped(&handle, token)` and `MainHandle::post_scoped(Some(token), job)` discard the work when the token is cancelled. A widget that starts work keeps a `TaskScope`; unmounting the widget drops the scope and cancels everything it started. A write to a signal that no longer exists returns `MailboxError::Closed`, and the worker can stop.
- `current_main_handle()` returns the handle of the host created on this thread, for code mounted without access to the host (catalog pages, widget factories).

```rust
use iron_engine_ui::core::conductor::{HeadlessHost, TaskScope};
use iron_engine_ui::prelude::*;

let mut host = HeadlessHost::new(); // in a real app: app.main_handle()
let progress = Signal::new(0.0_f32);
let scope = TaskScope::new(); // kept by the widget that owns the work
let remote = progress.remote_scoped(&host.handle(), scope.token());
let worker = std::thread::spawn(move || {
    for step in 1..=10 {
        if remote.set(step as f32 / 10.0).is_err() {
            return; // widget unmounted or work cancelled
        }
    }
});
let _ = worker.join();
host.drain();
assert_eq!(progress.get(), 1.0);
```

**Background work by task nature.** Computation and I/O do not run on the UI thread or on loose threads: `spawn_with(traits, job, then)` (re-exported in `iron_engine_ui::core::conductor`) picks the executor from the `Traits`.

| Executor | For | How |
|---|---|---|
| Main | widgets, signals | `MainHandle::post`/`post_with(Priority::Urgent, ...)` |
| Io | what may block: disk, persistence, telemetry | `Traits::io()`, `Traits::io().serial("resource")` for FIFO order per resource; `spawn_blocking(name, ...)` is the shortcut with `serial(name)` |
| Compute | computation that never blocks: curves, image kernels, heavy layout | `Traits::compute()`, `.background()` for what nobody waits to see |

Rules: never block in a `Compute` job (disk, network and `recv` go to `Io`); the result returns through the UI, with `spawn_with_main(traits, &handle, job, |ctx, result| ...)` (posts to the normal queue), a `RemoteSignal` or `then = || handle.wake()`. The pools only create threads on first use and sleep on a `Condvar` when empty: a still screen still has no work. On the web everything runs immediately, on the page thread. `executor_stats()` feeds the `executors` section of telemetry. Details in the [conductor README](../iron-engine-runtime/README.md).

```rust
use iron_engine_ui::core::conductor::{spawn_with_main, HeadlessHost, Traits};
use std::time::Duration;

let mut host = HeadlessHost::new();
let posted = spawn_with_main(
    Traits::compute(),
    &host.handle(),
    || (0..1_000u64).map(|i| i * i).sum::<u64>(), // computation off the UI
    |ctx, sum| {
        let _ = sum; // on the UI: update the signal or the widget
        ctx.request_redraw();
    },
)?;
assert_eq!(posted.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));
host.drain();
# Ok::<(), iron_engine_ui::core::conductor::SpawnError>(())
```

The three internal workers use the same pieces: docking layout persistence (`spawn_blocking`, the `iron-workspace-io` sequence of the I/O executor, + `Reply` + the workspace `TaskScope`), GPU initialization (`spawn_blocking_thread`, on its own thread so it never waits behind a disk write, with the token checked between adapter and device) and GPU completion (a `Conductor` with a one-message mailbox and `Overflow::DropNewest`). The executor that spun in a loop (`block_on_safe`) was replaced by `iron_engine_runtime::conductor::block_on`, which sleeps between wake-ups.

### Migrating from TaskSender to MainHandle

`TaskQueue`, `TaskSender`, `AppTask`, `WinitApp::task_sender` and `WinitApp::set_task_wakeup_notifier` no longer exist. Replace them as follows:

| Old form | Now |
|---|---|
| `app.task_sender()` returning `TaskSender<AppTask>` | `app.main_handle()` returning `MainHandle` |
| `sender.send(Box::new(\|app\| ...))` | `handle.post(\|ctx\| ...)?`, with `ctx: &mut dyn MainContext` |
| reply through your own channel | `handle.ask(\|ctx\| value)?` returning `Reply<T>` (`recv_timeout` or `.await`) |
| `app.set_task_wakeup_notifier(f)` | `app.set_main_wake_notifier(f)` |
| `Rc<RefCell<...>>` + `TaskSender` to update text/progress | `signal.remote(&handle)` and `remote.set(value)` |
| generic `TaskQueue<M>` | `iron_engine_runtime::conductor::Mailbox::bounded(n, Overflow::...)` |

Behavior differences: the old `AppTask` received the whole host and, after running, redrew all windows. Whoever still needs the concrete `WinitApp` uses `handle.post(window::app::host_job(|app| ...))`; the job runs only if the context is a `WinitApp`. A job only redraws if it asks (`ctx.request_redraw()`) or if it writes to a signal bound to a widget, and then only that widget's window. The wake-up is grouped: three jobs before the drain call the notifier once. The host mailbox accepts 4096 jobs; above that `post` returns `MailboxError::Full`. To update values from another thread, prefer `RemoteSignal` (`signal.remote(&handle)`).

## Platform services

`PlatformServices` groups `ClipboardService`, `FileDialogService` and `OpenUrlService`. None of them calls PowerShell or `rundll32`. The FFI lives in `iron-platform-windows`, with no third-party libraries.

| Service | Windows | macOS | Linux |
|---|---|---|---|
| Clipboard | Win32 `CF_UNICODETEXT`, no process, identical text on the round trip | `Unsupported` | `Unsupported` |
| Dialogs | `IFileOpenDialog`/`IFileSaveDialog`, filters and owner window | `Unsupported` | `Unsupported` |
| URLs | `ShellExecuteW` | `Unsupported` | `Unsupported` |

### Platform contracts

- The services above are facades over the `iron_platform` traits (re-exported in `iron_engine_ui::platform`). `iron_engine_ui::platform::detect()` (or `shared()`) picks the implementation; `services/` and the rest of the engine have no `cfg(target_os)`.
- On macOS and Linux, clipboard and open URL return `ServiceError::Unsupported`, as the dialogs do. The contract is honest until a real native implementation exists.
- **Injection:** `PlatformServices::from_platform(bundle)`, `ClipboardService::with_backend`, `FileDialogService::with_dialogs` and `OpenUrlService::with_opener` accept any implementation; `iron_engine_ui::platform::mock::MockPlatform::services()` provides an in-memory, deterministic bundle.
- **Storage:** `KeyValueWorkspaceStorage` keeps the docking layout in any `KeyValueStorage` (files, memory, in the future `localStorage`). `FileWorkspaceStorage` keeps the `.bak` recovery; only the data directory resolution comes from the platform.
- **Memory budget:** `OsMemoryBudgetPolicy`, `OsBudgetStatus` and `OsBudgetSnapshot` (formerly named after Windows: `WindowsMemoryPolicy`, `WindowsBudgetStatus`, `WindowsBudgetSnapshot`, which were removed). The same applies to `configure_os_memory_budget`, `update_os_memory_budget`, `new_with_os_memory_budget`, `with_os_memory_policy` and the field `GpuAdmissionStats::os_budget`; the latter, being a field, has no alias.
- **`GpuProfile`:** when installing the backend, the host classifies the adapter by device type, PCI vendor id, limits and downlevel capabilities (`WinitApp::gpu_profile()`), and derives from that the frames-in-flight limits, the logical watermarks and the OS budget policy, except what the app set with `with_gpu_frame_policy` or `with_os_memory_policy`.

- **URLs.** `OpenUrlService::open_url(&self, url)` is an instance method; there is also the shortcut `PlatformServices::open_url(url)`. Only `http`, `https` and `mailto` pass, case-insensitively. These are refused: `file:`, `javascript:`, any other scheme, spaces or control characters (including at the start), backslashes, an empty host and `user:pass@` credentials. `OpenUrlService::validate_url` does only the validation. `OpenUrlService::new_isolated()` records URLs in `opened()` without opening a browser. `PlatformServices::new_isolated()` already uses it. `OpenUrlService` is not `Copy`.
- **Dialogs without blocking the UI.** `open_file_async(options, on_done)` and `save_file_async` open the dialog on a dedicated STA thread. The result goes to `on_done` on that thread, and the app forwards it to the UI through a `RemoteSignal` or the host's `MainHandle`. The window keeps painting and animating while the dialog is open. `FileDialogOptions` gathers title, folder, suggested name, `FileFilter` and `with_owner(&window)`, which makes the dialog modal to the window. The synchronous forms `open_file`, `save_file`, `open_file_with` and `save_file_with` remain available for tests and tools; they block the caller. `MockDialogResponse` applies to both forms. With a mock, `on_done` runs before returning.
- **Copy and paste in widgets.** `Md3TextField` and `Md3CodeEditor` handle Ctrl+C, Ctrl+X, Ctrl+V and Ctrl+A. Ctrl is the host's primary modifier, and AltGr does not trigger the shortcuts. The widgets use the clipboard installed on the UI thread (`install_widget_clipboard`, `PlatformServices::install_for_widgets`). `WinitApp::run` installs `ClipboardService::new()` if the app did not install another. Without an installation, each thread uses an isolated in-memory buffer, so headless tests never touch the OS clipboard. Passwords are never copied or cut; pasting into them is allowed. Read-only fields and editors copy, but do not cut or paste. The single-line field removes line breaks when pasting. The editor normalizes them to `\n`. `selected_text()` returns `None` for a password. `paste_text()` lets app menus paste without simulating keys.

## Window icon

`WinitApp::with_window_icon(rgba, width, height)` sets the icon of native windows (title bar, taskbar and Alt+Tab) from already decoded pixels: `width * height` pixels of 4 bytes RGBA, row by row. The library does not decode PNG or ICO, so the application embeds the ready bytes, for example with `include_bytes!`. Data of the wrong size is refused with an error. It applies to windows created after the call, including secondary ones. In the browser it is ignored; the page favicon applies there.

```rust,no_run
# use iron_engine_ui::window::WinitApp;
let pixels = vec![0u8; 64 * 64 * 4]; // raw RGBA
let app = WinitApp::new("My app", 800, 600).with_window_icon(pixels, 64, 64)?;
# let _ = app;
# Ok::<(), iron_engine_ui::window::WindowIconError>(())
```

On Windows, winit sets the small window icon. The large taskbar and Alt+Tab icon comes from the icon embedded in the executable, when present, or from the enlarged small one. To embed the icon in the `.exe` without dependencies, see the gallery's `build.rs`, which uses the Windows SDK `rc.exe`.

`UiMetrics` separates logical typography from physical DPI. `UiDensity::{Compact, Standard, Comfortable}` adjusts the default heights/paddings of controls by -8/0/+8 dp, preserving room for the text. The scale is validated in `0.5..=3.0`; the replay contract covers 100/125/150/200%, with three densities at 200%. The authored sizes are not overwritten cumulatively.

```rust,no_run
use iron_engine_ui::{prelude::*, window::WinitApp};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = WinitApp::new("My app", 900, 700)
        .with_ui_metrics(UiMetrics::new(2.0, UiDensity::Comfortable)?)
        .with_root(Md3ScrollView::new(Md3TextField::new("Full name")));
    let handle = app.main_handle();
    // Can be called by a button or worker; the host wakes up and redoes the layout.
    handle.post(|ctx| {
        ctx.set_ui_metrics(UiMetrics::default());
    })?;
    app.run()
}
```

`WinitApp::set_ui_metrics` invalidates all windows, keeps the tree and does not schedule a redraw when the value is already equal. Custom hosts configure `ThemeManager::set_ui_metrics`; the common pipeline propagates the policy to `CssContext`, dynamic content, tabs, modal and MDI. For independent layout use `CssContext::new(...).with_ui_metrics(metrics)`. `em`/`rem` follow the scale once; `dp`/`px` keep the authored dimensions.

Texts, buttons/chips, fields/errors/cursor, Select, editor, menus/tooltips, pickers, navigation, badges, tables and docking/MDI titles use the policy. Long labels wrap into lines; chrome with limited horizontal space uses an ellipsis per grapheme, preserving the full semantic name. The table shares row heights between measurement, painting and selection and clips each column. Modal has an internal scroll viewport, including for revealing content by keyboard. For MDI panels with content larger than the available area, compose `Md3ScrollView` as in any other viewport.

Density is not a transformation of the whole interface: icons, FAB, checkbox/switch without text, dividers, radii, effects and dimensions explicitly chosen by the consumer keep their logical geometry. Tiles get a minimum height of 120 dp and intrinsic growth. A fixed dimension imposed by the application can still clip content; containers smaller than the readable width of a calendar cell clip the cell, without painting over the neighbor. Custom widgets need to adopt `ctx.ui_metrics` for measurement/painting/input/semantics. The text scale configured in Windows is not imported automatically by this API.

Independent example: `cargo run --example ui_metrics_toolbox -p iron-engine-ui -- --text-scale=2 --density=comfortable`. In the gallery, the **Text** and **Density** menus use the same API; there are also `--text-scale=2` and `--density=compact|standard|comfortable` at startup. The gallery has no zoom or density engine of its own.

Compatibility with earlier code: `CssContext` gained `ui_metrics`; use `new`/`default` instead of a literal with the old list of fields. Controls with internal metrics must be built through their constructors. `TITLEBAR_HEIGHT`/`TAB_BAR_HEIGHT_DP` still represent the default values; for resolved geometry use `titlebar_height`/`tab_bar_rect`.

## Rendering quality

Primitives and text come out in **premultiplied** linear color, with the edge coverage applied only once (`BlendState::PREMULTIPLIED_ALPHA_BLENDING`): a white rectangle over white stays 255 at fractional edges. The quad of each primitive includes the anti-aliasing fringe, so fractional top/left edges do not lose coverage. The elevation shadow has two gaussian layers, key (30%) and ambient (15%), with offset, blur and spread from the `md.sys.elevation.level1..5` tokens; they stay only outside the shape, like `box-shadow`.

`OrderedRenderer` keeps scene, blur and opacity layers in `Rgba16Float` when the device supports it and the half-precision scene fits six times in the budget (the reserve the damage cache requires for blur and an opacity layer); otherwise it uses `Rgba8Unorm`. With the 256 MiB budget of the native host this covers viewports up to about 5.5 megapixels (2560x1600, 3440x1440); 4K stays in 8 bits. `intermediate_format()` reports the choice. The budget counts 8 bytes per pixel in `Rgba16Float`; a resize that no longer fits recreates the targets in 8 bits and never goes back to half precision on its own. Custom hosts choose with `MaterialComposer::new_with_format` (formats in `material::INTERMEDIATE_FORMATS`; `Err` if the device refuses) and must create their `PrimitiveRenderer`/`TextRenderer` with `scene_format()`. `MaterialComposer::new` stays at `Rgba8Unorm`.

### Migration: shadows

- `GpuPrimitiveInstance` gained `shadow_key: [f32; 4]` (attribute 9, 160-byte instance). Literals that list all fields must include it; prefer `..Default::default()`.
- `shadow_data` and `shadow_key` are layers `[offset_y, blur, spread, opacity]`. The first element used to be the level's `dp` (the shader used 0.6 x dp as the offset) and became the real offset. A layer with zero opacity is not drawn.
- `Elevation::to_shader_params()` returns the ambient layer; `to_key_shader_params()` returns the key. `GpuPrimitiveInstance::with_elevation(level)` fills both. `Elevation::shadow_geometry()` now really returns `(key, ambient)` and `shadow_layers()` returns `[key, ambient]`; level 4 uses the specification's `0 2px 3px 0` key.

```rust
use iron_engine_ui::render::GpuPrimitiveInstance;
use md3_design::tokens::Elevation;
let card = GpuPrimitiveInstance {
    bounds: [16.0, 16.0, 120.0, 80.0],
    corner_radii: [12.0; 4],
    bg_color: [1.0, 1.0, 1.0, 1.0],
    ..Default::default()
}
.with_elevation(Elevation::Level1);
assert_eq!(card.shadow_key, [1.0, 2.0, 0.0, 0.30]);
```

## Component states and accessibility

API changes, all additive except where noted:

- **Semantic tree.** `AccessibilityRole` is `#[non_exhaustive]` and gained `Heading`, `Link`, `Image`, `ComboBox`, `ListBox`, `ListBoxOption`, `Toolbar`, `Tooltip`, `Alert`, `Status`, `Grid`, `GridCell`, `ScrollBar` and `Navigation`; an external `match` needs a `_` arm. `AccessibleNode` gained the typed fields `toggled: Option<AccessibleToggled>`, `expanded`, `live: Option<AccessibleLive>` and `level`, with `with_toggled`, `with_selected`, `with_expanded`, `with_live` and `with_level`. The AccessKit bridge no longer infers the checkbox/switch state from `value == "checked"`: custom widgets must use `with_toggled`. `Group` now becomes `Role::Group` (before, `GenericContainer`). `AccessibilityRole::is_activatable` lists the roles with a click action.
- **Common state layer.** Switch, checkbox, chip and FAB paint hover 8%, focus 10% and pressed 10% (switch and checkbox in a 40 dp circle) and follow the MD3 disabled colors (content on_surface 38%, container 12%). A disabled widget does not react, does not consume and leaves the focus order.
- **`Md3Fab`**: `with_label` (accessible name), `with_disabled`, Button role with focus/disabled. `Md3Switch`/`Md3Checkbox`: `label` field and `with_label`/`with_disabled`.
- **`Md3Chip`**: `ChipKind { Assist, Filter, Input, Suggestion }` (default `Filter`, the previous behavior), constructors `assist`/`filter`/`input`/`suggestion` and builders `with_disabled`, `with_selected(impl Into<Prop<bool>>)` (two-way with a writable signal), `with_on_click`, `with_on_change`, `with_on_remove`. Only Filter toggles (CheckBox role with `toggled`); Assist/Suggestion are Button; Input removes by x, Delete/Backspace or the virtual node "Remove ...". `Md3Chip` no longer derives `PartialEq`/`Debug` automatically (equivalent manual implementations).
- **`Md3Button`**: disabled Text and Outlined get no container (Outlined keeps a 12% outline); press ripple (`ripple_state`) on PointerDown and on keyboard, off with reduced motion; `with_selected` exposes the current item of a set (gallery catalog).
- **Primitives**: `Md3Divider::horizontal_default`, `Md3Badge::*_default`, `Md3Surface::default` and `Md3Icon::from_path` resolve the theme's outline_variant, error/on_error, surface and on_surface_variant at paint time (field `use_theme_colors`/`use_theme_defaults`). A color explicitly assigned to the field still wins.
- **`Md3Select`**: ComboBox role with `expanded` and virtual `ListBoxOption` options when open. Arrows only move `highlighted_index()`; Enter/Space/click confirm and call `on_change`/`with_on_change`; Esc closes without changing the selection (before, arrows changed the selection right away). Layout no longer clones the widget.
- **Menus**: `Md3ContextMenu::place_in(anchor, viewport)` flips upward, clamps to the viewport and scrolls; `Md3MenuButton` and the tabs context menu use the same rule, and the tabs one is painted in the window viewport.
- **`Md3InternalWindow`**: close/maximize/minimize buttons with Material Symbols icons (when the font is embedded) or SVG (`Md3IconPaths::MINIMIZE`, `CROP_SQUARE`, `FILTER_NONE`), virtual Button nodes ("Close", "Maximize"/"Restore", "Minimize"/"Restore") that a screen reader can activate, `WindowControl`, `control_id`, `control_rect`, `activate_control` and Ctrl+F4/F9/F10 shortcuts also outside the workspace. **Behavior change:** the buttons act on PointerUp inside the same button, no longer on PointerDown.
- **`DockTabGroup`**: focusable TabList with virtual Tab tabs (`selected`, "Modified") and "Close ..." buttons; with the bar focused, left/right/Home/End select, Delete asks for closing (always through the workspace veto) and Shift+F10 or the menu key open the context menu. `tab_semantic_ids`, `is_bar_focused`.
- **`Md3AdaptiveScaffold`**: `NavigationMode { BottomBar, Rail, Drawer }`, `navigation_mode(width)` and `navigation_mode_for_size_class` (the old string names were removed). The limits come from `WindowSizeClass` (Expanded now gives a drawer by class too, as it already did by width). Destinations exposed as virtual Tab nodes with `selected`, activatable by assistive technology (`item_id`).
- **`Md3DatePicker`**: `CalendarLocale` (`pt_br()`, `en_us()`, `with_first_weekday`, `format_date`) through `with_locale`; `today`/`with_today` marks today; `Default` uses the current month of the clock (UTC) and selects no date. pt-BR remains the default locale and an explicit option.
- **`Md3Transform`**: with a singular matrix or opacity 0 the pointer is ignored, but keyboard, focus, blur and accessible actions still reach the content.
- **`Md3Carousel`**: the horizontal wheel accumulates 40 dp and changes at most one page per gesture (the gesture ends after 150 ms without events).
- **Others**: `Md3Text::with_heading_level` (Heading role; `Md3Text::heading` uses level 2), `Md3SelectableTile` exposes `selected`, `Md3MenuButton` exposes `expanded`.

Automated validation: `tests/revision_8_states_a11y.rs` and the matrix test that requires its own semantic node for every focusable widget and no reaction from the disabled fixtures. The real announcement in Narrator and NVDA still needs checking by a person.

## Dependency versions

taffy 0.10.1 to 0.15.0, accesskit 0.24.1 to 0.25.1 and accesskit_winit 0.33.2 to 0.34.1 (still on winit 0.30.13; wgpu does not change). MSRV remains 1.90. The taffy types still appear in the public API (`FlexDivStyle`, `LayoutPosition`, `LayoutEngine::inner_taffy`), so whoever uses these types directly must migrate:

- **Alignments.** Variants became constants: `AlignItems::Center` to `AlignItems::CENTER`, `JustifyContent::SpaceBetween` to `JustifyContent::SPACE_BETWEEN`, `FlexStart` to `FLEX_START` etc. The `FlexDivStyle` fields are still `Option<...>`; `None` becomes taffy's new `NORMAL`, which is equivalent to the old `None`.
- **`LayoutPosition`** (= `taffy::Position`) gained `Static`, `Fixed` and `Sticky`. The `FlexDivStyle` default is still `Relative`. The engine positions each box relative to its parent, so every node is still the containing block of absolute children: `Static` is treated as `Relative` without insets, `Fixed` as `Absolute` relative to the parent (not the window) and `Sticky` as taffy computes it (same as `Static`, without sticking). Whoever builds a `taffy::Style` by hand for a container must use `position: Position::Relative`, because taffy's `Style::default()` is now `Static`.
- **`min_size`/`max_size`** of `taffy::Style` are now `LengthPercentageAuto` (before, `Dimension`). New `CssValue::to_taffy_length_percentage_auto`.
- **Measurement.** The `compute_layout_with_measure` callback receives `LayoutInput`; `LayoutEngine` calls `taffy::compute_leaf_layout` and keeps the same contract for `TextMeasure` and height measurement.
- **AccessKit.** `accesskit::Tree` became `TreeInfo` (the old alias is deprecated). No public type of the library changed.

Geometry: the test `examples/iron-gallery/src/demos/geometry_dump.rs` records boxes, text, hit boxes and paint commands of all gallery pages at 360, 900 and 1400 dp. Before and after are identical, except for the page "Component transforms": the card grows from 184 to 208 dp because the new taffy measures the card's intrinsic height at the width already limited by `max-width: 85%` (238 dp, not 280 dp), so the title wraps onto two lines as in the final layout; the matching changelog entry is #1208 of 0.15. Before, the "Test action" button was cut off by 8 dp.

## Support status

`Md3Carousel`/`CarouselController` compose real pages and keep only one strip in the layout; the supplied widgets stay retained to preserve state. This is the eager mode (`Md3Carousel::new`); the lazy mode, with a provider and a bounded LRU cache, is in [Lazy pages, touch and text geometry](#lazy-pages-touch-and-text-geometry). `CornerGeometry` can be configured per surface or by the theme. `md3_design::color::Oklch`, `contrast_ratio` and `readable_foreground` complement HCT; the audited text pairs of the theme pass through the contrast policy.

`Md3Material` integrates materials automatically into `WinitApp`, in the main window as well as in secondary ones, MDI and modals. The host preserves the order between surfaces, texts, materials and foreground. `with_theme_surface()` resolves tint/fallback from the theme; high contrast and `ThemeManager::set_reduced_transparency(true)` use an opaque background without refraction. Custom transparency still requires checking the contrast of the composed background.

`Md3Transform` applies translation, scale, rotation and group opacity to real widgets, without changing the Flexbox allocation. The default pivot is the top-left corner; `with_pivot([0.5, 0.5])` follows the center on resize. The inverse feeds pointer/capture/scroll, clips are transformed and accessible bounds are AABBs in window space. `with_motion` uses the existing spring player, preserving position/velocity on retarget. Opacity affects painting: zero does not unmount or disable the controls.

```rust,no_run
use iron_engine_ui::prelude::*;
use iron_engine_ui::prelude::motion::*;
let motion = MotionController::default();
let form = FlexContainer::col()
    .with_child(Md3TextField::new("Name"))
    .with_child(Md3Button::new("Save", ButtonVariant::Filled));
let material = Md3Material::new(MaterialStyle::default(), form).with_theme_surface();
let view = Md3Transform::new(Affine2::IDENTITY, material).with_motion(
    motion.clone(), TransformPose::default(),
    TransformPose { translation: [40.0, 12.0], rotation: 0.08, opacity: 0.8, ..Default::default() }
);
motion.set_target(1.0);
// Mount `view` in WinitApp::with_root. The gallery uses the same API.
```

Custom hosts must collect `RenderOutput::scene` and `overlay_scene`, concatenate the layers and run `OrderedRenderer`/`OrderedFrame`. The old flat output preserves the opaque fallback of materials, but does not represent general transforms. For transformed semantics, use `AccessibilityTree::build_from_tree_with_hits`. `MaterialComposer` remains available for explicit low-level composition. `WidgetHitBox` now has `geometry: Option<HitGeometry>` and implements `Clone`, without `Copy`; output constructors/builders avoid depending on evolving public literals.

The native compositor allocates linear RGBA8 intermediates on demand and converts at presentation; the retained budget is 256 MiB per viewport. A rejected blur uses an opaque surface; opacity without room for snapshots uses an opaque group. If not even the base scene fits, the direct executor keeps transforms/clips/order and uses opaque materials, with no color intermediates. Numerically singular/non-finite transforms and scopes beyond 32 clips are suppressed in painting/hit-testing. Transformed text rasterization follows the largest singular scale, capped at 16x. Effect resources are released on suspend/minimize and recreated on resume. Trees without effects keep the flat path, but the ordered executor (pipelines, atlas, scene summary) stays alive for the next screen with effects; `WinitApp::with_ordered_scene_cache(true)` makes every screen use the ordered executor and its damage cache. Custom effects opt in with `Widget::requires_ordered_paint`. The ordered executor already keeps a damage cache and grouped uploads, described below. The offscreen timing profile already covers 1080p/4K; there is logical tracking of pending resources and allocator/Windows sampling, described below. Native loads, presentation and unobserved physical peaks still need checking on real hardware.

`OrderedRenderer` reuses the ready scene when the commands do not change. The comparison uses a 64-bit structural summary per command, primitive and text, computed once when the frame is planned; the cache stores this summary and the physical bounds, never a copy of texts, vectors or primitives. A 64-bit collision would leave a frame unrepainted; this is the accepted trade-off. On changes, it rebuilds a conservative physical region; it also captures the surroundings needed for blur and propagates dependencies between materials. Movement, removal, order, opacity, DPI, font, clear and resize invalidate the corresponding content. The direct fallback paints fully. Insufficient budgets or metadata above the limit disable retention, preserving rendering.

The cache retains the summary of a single scene; scenes whose commands exceed 8 MiB of metadata are not retained; `set_scene_cache_budget_bytes` configures this limit. `set_damage_cache_enabled(false)` provides the full-repaint reference. Custom hosts must submit encoders in the order they were encoded and call `invalidate_cache()` if they discard an encoder or change external assets. Invalidation also forces restoration of the GPU atlas.

Each ordered scene writes uniforms, primitives and glyphs with a single queue write (`Queue::write_buffer_with`) into a persistent slice reserved for that encoder until it completes or is discarded; several frames encoded before the submit use distinct slices. Contiguous `Paint`/`ScopedPaint` commands share a single render pass (`CompositionStats::draw_passes`), switching pipeline and dynamic uniform offset (`uniform_slots`); the pass closes only at materials, opacity and the end of the scene. Opaque fallbacks may use separate uploads. Primitives and glyphs outside the damage are discarded. Consecutive batches of primitives with compatible matrix/clips are merged, respecting text, material and opacity barriers. The atlas sends the rows changed by the encoder once, preserving order even with several frames before the submit. Material parameters have a cache limited to 32 entries; presentation and the blur/opacity passes reuse their bind groups while views and parameters do not change. Presentation clears (does not load) the swapchain it will overwrite. Opacity captures only the intersection of the group with the damage and reuses the capacity of the targets.

`OrderedRenderer::last_frame_stats()` exposes `CompositionStats`: repainted pixels, batches, instances, atlas/vertex bytes, material copies and retained storage. On native hosts, `UiDiagnostics::frame_snapshot()[i].composition` contains these counters when the window uses ordered composition; the flat path returns `None`. They are counters of encoded work, separate from the optional GPU timestamps and from physical latency. The historical material/upload counters do not total VRAM. The `gpu_memory` field adds the logical record of pending resources described below, without measuring residency or the physical memory of the driver. The cache does not avoid layout, command construction/comparison or presentation when the host requests a redraw.

Blur keeps an LRU pool of regions of exact size/depth, with default capacity 4 and a limit configurable from 1 to 16 through `set_blur_pool_capacity`. Capacity 1 reproduces the previous policy for comparison. Every entry shares the viewport texture budget; old regions are also discarded when opacity snapshots need space. The reuse is of storage: each material always captures the current background. `CompositionStats` and `MaterialComposer::blur_pool_stats()` expose hits, misses, evictions, allocations, entries and bytes; custom hosts call `MaterialComposer::begin_frame()` to zero the counters before encoding their frame. Resize and `release_scratch` release the pool. Resources still referenced by in-flight commands are not a measured memory peak in these counters.

`GpuProfiler` measures optional GPU intervals, with timestamps and asynchronous readback. The device must enable `wgpu::Features::TIMESTAMP_QUERY` when the adapter supports it. `GpuProfiler::measure(encoder, tag, |encoder| ...)` delimits work in the same encoder, including isolated calls to the compositor. The API creates no submits, timers, polls or waits. The ring accepts 1 to 64 slots; when full, rendering continues without capturing the sample. The history keeps up to 256 results; `counters()` reports drops/errors. Encoders discarded before the submit release their slots. Hosts must process their normal submits/polls to complete callbacks. Without support, the API runs the closure and does not invent a zero time.

`OrderedRenderer::enable_gpu_profiling(device, queue, slots)` measures the whole ordered scene; `drain_gpu_samples()` collects results identified by `CompositionStats::gpu_profile_tag`, and `disable_gpu_profiling()` ends the instrumentation. On native hosts, `with_diagnostics` requests optional timestamps with a fallback for a device without that feature. `UiDiagnostics::gpu_snapshot()` preserves the window and the tag; collection happens in existing event loop iterations with a non-blocking poll, without waking the interface just for metrics. The latest samples may remain pending on close/suspend. The flat path keeps CPU milestones, with no automatic GPU envelope.

Timestamps delimit GPU commands and barriers between markers; they do not include the CPU time to build/layout widgets, waiting in the queue before the first marker, all implicit driver transfers or physical presentation. The instrumentation also has a cost. The offline example `composition_profile` exports encoding CPU and GPU separately, with cold/warm-up/measurement phases, policy order inverted on the second repetition and exact pixel checking between policies. It measures an isolated material pair, a static scene and a changed background at 1080p/4K:

```powershell
cargo run --offline --release -p iron-engine-ui --example composition_profile -- target/composition-profile.csv 64
python tools/summarize-composition-profile.py target/composition-profile.csv target/composition-summary.json
```

The GPU wait used by the offline CLI is outside the CPU measurement; it was not added to the native host. The results are synthetic loads, not a promise of FPS or user latency.

Memory tracking is optional. `GpuMemoryTracker::new()` enables a shareable record; `GpuMemoryTracker::default()` leaves it disabled, with no record or memory callbacks. Pass the same tracker to the `new_with_memory` constructors of `OrderedRenderer`, `MaterialComposer`, `PrimitiveRenderer`, `TextRenderer` and `GpuProfiler` to aggregate device resources. The native host now enables the tracker by default for the global policy. `WinitApp::with_gpu_memory_tracker` lets you supply your own record without timestamps; `with_diagnostics` also enables tracking and shares the record between the flat path and the ordered windows. To turn off only the tracking after configuring diagnostics, apply `with_gpu_memory_tracker(GpuMemoryTracker::default())` last.

`GpuMemoryTracker::snapshot()` distinguishes retained logical payload, referenced by pending work, and discarded by the engine but still pending. Resources shared by several passes/frames count only once. `live_bytes = retained_bytes + retired_pending_bytes`; `pending_bytes` overlaps the retained and must not be added to `live_bytes`. Each ordered render registers a single scope: all resources it touches get a pending reference and a single completion/discard callback releases them. "Pending" includes commands not yet submitted and completions not yet processed by the host; it does not mean instantaneous GPU activity. `pending_scopes` counts render calls/registered scopes, not submits nor necessarily command buffers. `reset_peaks` keeps the current values as the base.

The logical coverage includes material/atlas textures, vertex/uniform buffers, upload staging and profiling buffers. It uses payload sizes; it does not include physical alignment/tiling, pipelines, samplers, native query storage, external outputs/swapchains or driver memory. External clones of GPU handles are also outside the library's ownership record. Hosts that use the compositor's borrowed view/texture in their own commands call `track_scene_usage(encoder)`; `track_scope` registers a custom scope. `CompositionStats::gpu_memory` carries the snapshot after encoding; on native hosts with a shared tracker, it is the device aggregate, not a total to add per window.

`OrderedRenderer::release_material_scratch()` releases the blur/opacity retention preserving the ready scene. The returned number is payload withdrawn from the cache, not VRAM immediately returned: references from pending commands stay in the record until they complete/are discarded. There is no wait, timer, new submit or change of quality. The materials budget still limits retained textures per viewport; the global policy below controls admission/pressure and is not a physical VRAM ceiling.

`GpuMemoryProbe::new(&adapter.get_info())` offers explicit observations of `Device::generate_allocator_report()` and, on Windows, local and non-local usage/budget of the process through DXGI. Selection rejects unknown identity or ambiguous identical GPUs; it does not silently pick another adapter. Unavailable fields stay `None`. `sample(&device)` aggregates only numbers, without exporting resource labels, and does no poll/submit/wait. It may allocate when generating the backend report, so it stays outside the measured path. Its peaks are maxima of the samples: they do not represent a guaranteed instantaneous physical peak nor the global memory of all processes. On UMA, local memory does not imply dedicated VRAM.

The replay CLI uses only these APIs, encodes one/three frames before the submit, alternates pool capacity, resizes and drops the renderer with pending work. Then it checks the pixels against the reference without tracking:

```powershell
cargo run --offline --release -p iron-engine-ui --example gpu_memory_profile -- target/gpu-memory.csv
```

The waits/readbacks of this CLI are offline. They were not added to the interface. Tracking also has a CPU cost; timing measurements must compare the same instrumentation configuration.

The example `native_timing` records host CPU milestones and exports CSV after the window closes. With `native_timing -- target/native.csv --material`, it mounts `Md3Material` and also exports the completed GPU intervals, correlated by tag; unavailable/pending fields stay empty. `present_called` is the return of the present call, not a physical measurement of the monitor. Text uses runs with direction/script and grapheme selection; bidi affinities, per-character accessible positions and sessions with screen readers still need checking on Windows.

Version 0.6, with an evolving API. Constructors/builders are preferred over struct literals. Local Windows tests and offscreen GPU tests do not prove operational macOS/Linux support. CI and manual scripts are part of each platform's acceptance. Suspension, screen readers, monitor change and presentation need their own native validation. This version is not declared production-ready just because it compiles. Licenses of dependencies and of the embedded assets must accompany the distribution; Material Symbols keeps its license/provenance in `md3-icons/assets/material-symbols`.


### Global frame admission and memory pressure

`WinitApp` shares a `GpuFrameGovernor` between the main window and all detached windows. The default admits **two frames in total**, counted from before the acquisition of the surface/encoding until the observed GPU completion. Do not confuse this number with `GpuMemorySnapshot::pending_scopes`, which counts render calls. The surface configuration uses a desired latency of at most two and respects the limit of one; this wgpu field is a hint to the backend.

```rust,no_run
use iron_engine_ui::{window::WinitApp, render::GpuFramePolicy};
let app = WinitApp::new("My app", 1200, 800)
    .with_gpu_frame_policy(GpuFramePolicy {
        max_frames_in_flight: 2,
        memory_high_bytes: 512 * 1024 * 1024,
        memory_low_bytes: 384 * 1024 * 1024,
    })?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Configure before `run()`. `gpu_admission_stats()` reports admitted, deferred, occupancy/peaks, reserved estimates, waiting clients and frames under pressure. Each window takes at most one position in the FIFO queue of deferred redraws. The queue stores IDs; input, focus and actions are still processed and the next redraw uses the current state. Closing, hiding or suspending a window cancels its wait, without pretending its GPU commands have already finished.

The budget is **global and logical, with a soft limit**: it conservatively sums instrumented live payload and estimates of new allocations. In the host, the per-frame estimate is four RGBA surfaces of the viewport's physical size plus 1 MiB for uploads; arbitrary scenes may exceed it. The high/low thresholds of 512/384 MiB keep hysteresis. Under pressure, the library releases blur/opacity scratch of all viewports, preserves ready scenes and allows only one frame at a time. An isolated frame may exceed the threshold so that a large scene or retained memory does not cause a deadlock. The frame limit is hard; the memory limit is soft. Estimates and live bytes may overlap: they are not a VRAM total.

No quality, contrast or effect is silently reduced. Retained scenes/atlases, external resources, driver and swapchains may exceed the logical budget. The dynamic DXGI integration described below adds pressure through the process budget; there is no control of physical residency. Disabling the tracker keeps the frame limit and the OS budget, but the logical part then considers only estimates/reservations.

Custom GPU consumers can share `GpuFrameGovernor` and `GpuMemoryTracker`, call `try_acquire(client_id, live_bytes, estimated_new_bytes)` before encoding and use `GpuFramePermit::attach` once per submitted frame. `None` means wait for a completion/invalidation, keeping input active. Dropping the permit/encoder/command buffer releases the reservation without a submit. The notifier must only post an event and runs outside the lock; on receiving the event, try the first window indicated by `next_waiter`. Use `cancel_waiter` for removed clients.

`window::GpuCompletionService` provides collection for native hosts: one thread per device and a one-notification mailbox, shared by the windows. `submit(permit, queue, encoder)` makes one submit and wakes the worker; it waits for the GPU with a 100 ms timeout off the interface thread. When idle, it sleeps on the channel, with no timer, new submit or periodic redraw request. The host receives a completion event and redraws only whoever was waiting. `is_failed()` signals a fatal poll error; errors do not artificially release reservations. Full device recovery remains a separate item. Surface acquisition/presentation and the driver itself may still impose a wait; this API does not promise zero physical latency.

Independent replay with two viewports, limits 1/2/3, forced pressure and pixel comparison at 1080p/4K:

```text
cargo run --offline --release -p iron-engine-ui --example gpu_admission_profile -- target/gpu-admission.csv
```

The CLI holds commands until the limit saturates to reproduce worst-case pending lifetimes; the native host submits immediately. Waits/readbacks of this consumer stay in the offline environment. Its data do not measure click latency or the native presentation rate.


### Dynamic memory budget on Windows

The policy is `OsMemoryBudgetPolicy` (defined in `iron-platform`, re-exported in `render`). Without explicit configuration, `WinitApp` takes it from the adapter's `GpuProfile` and it stays off where the platform has no OS budget; today only Windows has a source (DXGI), queried together with the completion worker. The library queries usage and budget of the **current process**, in the local and non-local segments, and re-evaluates the admission shared between windows. The DXGI monitor is created and queried in the worker; there is no OS query on the interface thread nor allocator report in the sampling path. `GpuMemoryProbe::sample_os()` offers this light query to custom hosts; `sample(&device)` remains available for explicit profiling with backend data.

```rust,no_run
use iron_engine_ui::{window::WinitApp, render::OsMemoryBudgetPolicy};
use std::time::Duration;
let app = WinitApp::new("My app", 1200, 800)
    .with_os_memory_policy(Some(OsMemoryBudgetPolicy {
        minimum_headroom_bytes: 64 * 1024 * 1024,
        headroom_basis_points: 1000,  // 10% margin
        recovery_basis_points: 500,  // another 5% to leave pressure
        sample_interval: Duration::from_millis(250),
        max_sample_age: Duration::from_secs(2),
    }))?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Configure before `run()`. `None` turns off only the OS query. On the other platforms it is disabled by default. The high limit of each segment is `budget - max(64 MiB, 10% of the budget)`, saturating at zero; to leave pressure, the projected usage must fall another 5% of the budget below that limit. Zero in the local budget is a valid value and causes pressure with positive demand. The non-local segment with usage/budget both zero is ignored; if active, it also takes part in the decision. Since the location of new allocations is unknown, the estimate is conservatively applied to each active segment.

The OS projection sums **observed process usage + reservations of admitted frames + estimate of the new frame**. It does not add the library's live payload: it is already represented in the process usage. Reservations may overlap with resources Windows already accounted for; they are a conservative margin, not an exact measurement of growth. The logical budget configured in `GpuFramePolicy` remains an independent condition. Pressure from any source causes global scratch trim and serialization; the frame limit stays hard and an isolated frame is still allowed to guarantee progress. There is no silent change of quality nor a guarantee against OOM/physical VRAM ceiling.

`GpuAdmissionStats::os_budget` exposes observation, effective limits, policy, timestamp, number of updates and availability: `Disabled`, `Pending`, `Available`, `Unavailable`, `Stale` or `Invalid`. Without an initial sample, with an expired sample or invalid identity/timestamp, the policy conservatively serializes and requests a refresh. An unavailable source falls back to the logical budget, without fabricating a zero budget/usage; custom hosts can get the reason through `GpuCompletionService::memory_budget_unavailable_reason()`. Out-of-order samples are ignored; a LUID different from the first valid adapter is rejected. DXGI selection still rejects ambiguous identical GPUs and uses node zero.

The initial collection and the suspend/resume refresh are asynchronous. During activity, new samples are taken at the worker's opportunities, with a default minimum interval of 250 ms; it is not a real-time deadline. At rest there is no timer, periodic new sample, submit or redraw. After inactivity, the next redraw checks validity and requests a refresh; there is no subscription to DXGI notifications for changes while fully idle. `refresh_memory_budget()` allows an explicit coalesced request, without a submit. The GPU worker timeout stays at 100 ms and its mailbox at one notification.

Custom hosts can use `GpuCompletionService::new_with_os_memory_budget(device, adapter_info, governor, policy, wake)` or publish observations through `configure_os_memory_budget`/`update_os_memory_budget` (in `GpuFrameGovernor`) before implementing their source. Configure the policy before starting the service; share the service/governor per device. No API writes DXGI reservations nor queries other processes. The service must stay alive while it is responsible for collection.

Independent consumer of the public API, without opening a window or submitting frames:

```text
cargo run --offline --release -p iron-engine-ui --example windows_budget_profile -- target/windows-budget.csv
```


## GPU lifecycle, preferences and components at rest

The host initializes instance/adapter/device in a worker. Device loss, OOM and internal failure use isolated generations, up to three recovery attempts, backoff on failed initialization and a 15 s timeout. Widgets, IDs and content keep belonging to the host. Validation failures are terminal until an explicit retry; they do not loop. `gpu_recovery_snapshot()` reports state/last failure and `retry_gpu_recovery()` allows resuming after exhaustion. This is not physical residency management nor a guarantee of recovery from a real driver failure. Creating/configuring surfaces and pipelines still has work on the UI thread. There is no error callback that automatically replaces the application content.

`with_gpu_recovery_policy` configures the contract before `run()`. `gpu_memory_tracker()` returns the tracker of the current generation: an earlier copy keeps representing the old resources until its callbacks finish. Old permits and callbacks do not change the counters of the replacement.

On Windows, the host follows high contrast, animations, transparency and text size by default, with read-only queries and settings/theme notifications from the window. The system text size multiplies the application scale (125% in the app with 150% in Windows results in 187.5%), and the application scale is still kept separately in `config().text_scale`. Unknown preferences preserve the last known state; they do not become `false`. `with_system_preferences(false, false)` turns off the tracking. The second option enables following the system light/dark and accent color, which becomes the seed color of the scheme; it is off by default to preserve the application's choice. `ThemeManager::set_system_preferences` allows integrating custom hosts; `SystemUiPreferences` gained `text_scale_percent` (build with `..Default::default()`).

`Widget::set_reduced_motion` propagates the policy to modal/MDI content, transforms, carousel, switches, checkboxes and progress. The override does not modify the application's controllers; when removed, the controller's explicit choice applies again. Direct gestures remain operative. New children inherit the policy during the default layout. Custom hosts that do not use `render_widget_tree` must supply this policy.

`InteractiveTransition` unifies normalized effects with physical presets, retarget without resetting position/velocity, bounded opacity exit and snap for reduced motion. Buttons animate the state layer; the scaffold animates the indicator; menus and modals animate group opacity in the ordered composition, including the exit. The action, focus and semantics follow the logical state immediately. Exiting content keeps no hit boxes or modal focus. `with_animated_states(false)`, `with_animated_navigation(false)` and `with_animated_reveal(false)` opt for immediate updates. They are not fixed-duration curves. Content of arbitrary layouts gets no automatic FLIP/geometry animation.

Motion/progress and text/modal controllers notify the host registered through `set_wakeup_notifier`; equal writes are silent. Subscriptions belong to the widget and are removed on unmount. `subscribe_disposable` allows motion/progress observers with explicit teardown; callbacks run after releasing the state borrow, allowing reading/reentrancy. `Signal::set` keeps the contract of always notifying; use `set_if_changed` when equality must be silent. These models belong to the UI thread; results from workers must enter through the host task queue.

Fields offer `with_readonly(true)` and `with_disabled(true)`: read-only preserves selection/focus and refuses writes, IME, undo and SetValue; disabled also removes focus/interaction. Select offers disabled and `set_selected_index`, which rejects invalid indices without changing the value. Keyboard navigation also handles invalid indices written directly into the public field. Switch/checkbox synchronize the spring targets with programmatic changes, besides user activation.

## Lazy pages, touch and text geometry

`Md3Carousel::new` still keeps all pages eager, including their local states. `lazy` and `with_provider` build only the visible pages and a bounded LRU cache (eight outside the visible region by default). `with_lazy_cache_capacity(0..=4096)` configures this retention; there is no vector proportional to the size of the collection. `CarouselPageProvider::release` receives the page before it is discarded to save data in the consumer's model. IDs stay stable while mounted or cached; rebuilding a discarded page requires identity/model supplied by the consumer. `invalidate_lazy_pages` allows refreshing the content, respecting the discard contract. `retained_page_count` diagnoses retained widgets, not the size of the external data.

The carousel keeps an integer origin and a local offset with precision rebasing; `scroll_offset()` returns f64. `position()` keeps the f32 API and loses precision for very high indices. `with_pinch_zoom` enables width zoom with an anchor and explicit limits. A cancelled pinch restores the initial geometry. This does not enlarge the application's global text.

```rust,no_run
# #[cfg(not(feature = "components-media"))]
# fn main() {}
# #[cfg(feature = "components-media")]
# fn main() -> Result<(), Box<dyn std::error::Error>> {
use iron_engine_ui::prelude::*;
use iron_engine_ui::prelude::gpu::*;
let controller = CarouselController::default();
let pages = Md3Carousel::lazy(100_000, controller.clone(), |index| {
    Box::new(Md3Text::new(format!("Item {}", index + 1)))
}).with_lazy_cache_capacity(4).with_pinch_zoom(120.0, 480.0);
controller.select(99_999);
let app = WinitApp::new("Toolbox", 900, 700)
    .with_root(pages)
    .with_gpu_recovery_policy(GpuRecoveryPolicy::default())?;
app.run()?;
# Ok(())
# }
```

`TouchGestureRouter` emulates the one-finger pointer and converts two contacts into `DomEventKind::Pinch`, cancelling the press and suppressing click until all fingers are lifted. The host uses the same interaction, hit-test/inverses of transforms and cancellation as the other inputs. Limit: 32 retained contacts. Windows/winit 0.30 provides touchscreen Touch; PinchGesture from a Windows touchpad is not promised. PinchGesture from backends that offer it is also forwarded. Continuous native docking by touch and touchscreen/touchpad hardware have not been checked.

`TextLayout` exposes `TextCaret`, `CaretAffinity`, `grapheme_metrics`, `caret`, `hit_test_caret` and `visual_caret_neighbor`. At bidi boundaries, Leading/Trailing may have different coordinates for the same logical index. Fields/editor keep affinity; vertical navigation in the editor preserves the visual x even when crossing short lines. Native TextRun geometry is per grapheme, split into directional fragments and with an inherited affine transform. Passwords use masked metrics and values. AccessKit 0.25 (like 0.24) uses u8 lengths: a line (run) with a UTF-8 grapheme above 255 bytes is left out of the native TextRuns; the other lines of the field are still announced and the selection is anchored to the nearest emitted run. Real IME and screen readers still need checking on Windows.

The UI-thread text cache is an LRU with a default ceiling of 512 shaping runs and 256 line-wrap results (adjustable through `set_cache_entry_limits`), sharing the default 8 MiB payload budget. Separate count limits prevent temporary shaping candidates from evicting all reusable wrap results. The wrap keys include text, resolved size and exact width; a font change invalidates both caches. `TextLayout::set_cache_budget` accepts 0 up to 64 MiB; zero turns off retention. `cache_stats`, `reset_cache_stats` and `clear_cache` expose combined estimated retention, peak, shaping and wrap hits/misses (`wrap_hits`/`wrap_misses`), wrap count (`wrap_entries`) and evictions. An entry is retained only if it takes at most a quarter of the budget (about 2 MiB by default); before, the criterion was 4096 bytes of text, and a 6 KB paragraph was shaped again on every call. The budget excludes shared fonts, allocator buckets and Arcs kept by the consumer. Eviction does not change the font revision nor invalidate pixels. A smaller budget may increase misses and worsen CPU time.

`toolbox_profile` measures text, a 100-component form, MDI subtrees and paths in release, without opening a window. `response_probe` measures dispatch/layout/shaping/CPU rasterization; `native_timing` is the separate manual scenario. None of these CPU numbers should be presented as input-to-photon or guaranteed FPS. Native telemetry visits active/pending events, without walking the whole history on every frame.

```text
cargo run --offline --release -p iron-engine-ui --example toolbox_profile
```

## New components, batch 1

First batch of the M3 Expressive catalog. All read the role colors of the `DynamicScheme`, use `UiMetrics` (density and text scale), state layers with the opacities of `md3_design::tokens::StateLayerOpacity`, the host focus indicator, activation by Enter/Space and ignore input when disabled. With no animation running, `tick` returns `false`. Programmatic changes (`set_selected`, `set_value`, `select`) do not fire callbacks; user actions fire the callback once per change.

| Component | Constructor | Highlights |
| --- | --- | --- |
| `Md3IconButton` | `new(icon, accessible_name)` | variants `IconButtonVariant::{Standard, Filled, Tonal, Outlined}`; `with_size(IconButtonSize::{ExtraSmall..ExtraLarge})` (32/40/56/96/136 dp); `with_width(IconButtonWidth::{Narrow, Default, Wide})`; `toggleable(selected_icon, selected)` with `with_on_change`; minimum touch target `MIN_TOUCH_TARGET_DP` (48 dp); round shape to square when selected and smaller when pressed, by Expressive spring. |
| `Md3ToggleButton` | `new(label, ToggleButtonVariant)` | `Filled`, `Tonal`, `Outlined`, `Elevated`; `with_selected(impl Into<Prop<bool>>)` (two-way with a writable signal), `with_icon`, `with_on_change(Fn(bool))`; corners interpolated with `CornerRadius4::interpolate` (20 to 12 dp, 8 dp pressed). |
| `Md3RadioButton` | `new(label)` | `with_selected`, `in_group(&RadioGroupController, index)`, `with_on_select`; `RadioButton` role with value `checked`/`unchecked`. |
| `Md3RadioGroup` | `new(name, options, RadioGroupController)` | one focus stop; arrows move and select (with wrap-around), Home/End; `with_on_change(Fn(usize))`; options as virtual `RadioButton` nodes and active descendant. |
| `Md3Slider` | `new(name, min, max, value)` | `with_steps(n)` (intermediate steps, as in Compose) with tick marks; arrows, PageUp/PageDown (10%), Home/End; drag with pointer capture; value label during the drag (`with_value_formatter`); `with_on_change(Fn(f32))`; 16 dp track, handle as a 4 x 44 dp bar and 6 dp gap; `Slider` role. |
| `Md3SegmentedButton` | `new(name, segments, SegmentedButtonMode)` returning `Result` | 2 to 5 `SegmentedButtonSegment`; `Single` or `Multi`; `with_selected_indices(impl Into<Prop<Vec<usize>>>)` (two-way with a writable signal), `set_selected_indices(&[usize])`, `with_on_change(Fn(&[usize]))`; check on the selected one, connected outline with corners only at the ends; arrows move the focus, Enter/Space toggle. |
| `Md3Tabs` | `new(name, Vec<TabItem>, TabsVariant)` | `Primary` (3 dp indicator at content width, stacked icon) and `Secondary` (2 dp at tab width); spring indicator; arrows/Home/End; scrolls horizontally (wheel) when it does not fit and reveals the selected tab; `with_on_selected(Fn(usize))`; `TabList`/`Tab` roles. Independent of the docking tab bar. |
| `Md3Snackbar` + `SnackbarController` | `Md3Snackbar::new(controller)` | `show(SnackbarMessage::new(text).with_action(..).with_dismiss_action().with_duration(..))` enqueues; `SnackbarDuration::{Short (4 s), Long (10 s), Indefinite, Seconds(f32)}` counted by `tick`; `set_on_result` receives `SnackbarResult::{ActionPerformed, Dismissed, TimedOut}` once per message; Escape closes; with no message the component collapses to zero height and rests. |

```rust,no_run
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

let snackbars = SnackbarController::new();
let feedback = snackbars.clone();
let mut root = FlexContainer::col();
root.add_child(
    Md3IconButton::new(Md3IconPaths::FAVORITE_BORDER, "Favorite")
        .with_variant(IconButtonVariant::Filled)
        .toggleable(Some(Md3IconPaths::FAVORITE))
        .with_on_change(move |on| {
            feedback.show(SnackbarMessage::new(if on { "Favorited" } else { "Removed" }))
        }),
);
root.add_child(Md3Slider::new("Volume", 0.0, 100.0, 40.0).with_steps(9));
root.add_child(Md3Tabs::new(
    "Sections",
    vec![TabItem::new("Home"), TabItem::new("Folders")],
    TabsVariant::Primary,
));
root.add_child(Md3Snackbar::new(snackbars));
WinitApp::new("Components", 800, 600).with_root(root).run()?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Accessibility: toggle buttons use `Button` with a typed state (`toggled`), the reader announces "toggle button"; `Md3RadioGroup` and the single-selection segmented button use the new `RadioGroup` role, the multi-selection one uses `Toolbar`; the snackbar is `Status` with a polite live region; the slider publishes value, minimum, maximum and step in `AccessibleNode::range` (`AccessibleRange`), and the native actions Increment, Decrement and SetValue reach the widget as `AccessibilitySetValue`. Narrator and NVDA have not been run. A visual check against the Material site references is still pending.

## New components, batch 2

Second batch, with the same conventions as the first (roles of the `DynamicScheme`, `UiMetrics`, `StateLayerOpacity`, host focus, Enter/Space, disabled ignores input, silent programmatic setters, one callback per user change, `tick` at rest returns `false`). Measures from the Compose Material 3 tokens (`*Tokens.kt`) when published; the approximations are listed in the limits below.

| Component | Constructor | Highlights |
| --- | --- | --- |
| `Md3LinearProgressIndicator` | `determinate(name, value)`, `indeterminate(name)`, `bound(name, ProgressController)` | 4 dp thickness, 4 dp gap between indicator and track (`with_track_gap`), 4 dp stop dot at the end of the track (`with_stop_indicator`); `with_wavy(true)`: 10 dp container, 3 dp amplitude (`with_amplitude`), length 40 dp determinate / 20 dp indeterminate (`with_wavelength`), flat below 10% and above 95%; `set_progress` animates by spring; `geometry(rect)` exposes segments, track and stop dot. `primary` indicator, `secondary_container` track. |
| `Md3CircularProgressIndicator` | same constructors | 40 dp (48 dp wavy), amplitude 1.6 dp, length 15 dp, 4 dp gap; `with_size`, `with_thickness`; `geometry(rect)` in turns. |
| `Md3LoadingIndicator` | `new(name)`, `determinate(name, progress)` | 48 dp container, 38 dp shape; `LoadingIndicatorVariant::{Uncontained, Contained}`; sequence SoftBurst, Cookie9, Pentagon, Pill, Sunny, Cookie4, Oval, one morph every 650 ms by spring (0.6 / 200) with 90 degrees per morph; `with_running_flag(Rc<Cell<bool>>)` pauses. |
| `Md3BadgedBox` | `new(widget, BadgeContent)` | `BadgeContent::{Dot, Count(u32), Text}`; 6 dp dot, 16 dp large badge with 4 dp padding and Label Small; `with_max_count` (default 999 gives "999+"); `Count(0)` hides; position of Compose's `BadgedBox` over the icon box (`with_anchor_size`); `error`/`on_error`. |
| `Md3TooltipBox` | `new(anchor, TooltipContent)` | `TooltipContent::plain(text)` and `rich(title, text)`; appears after `TOOLTIP_SHOW_DELAY` (0.5 s) of hover or focus, disappears on leaving, losing focus, pressing the anchor or with Escape; 4 dp above the anchor (below if it does not fit); plain: 24 dp min., 200 dp max., `inverse_surface`; rich: 320 dp max., `surface_container`, elevation 2. |
| `Md3ButtonGroup` | `new(name, Vec<ButtonGroupItem>, ButtonGroupVariant)` | `Standard` (gap by size, 12 dp in Small; the pressed button grows 15% and the neighbors yield, by spring) and `Connected` (2 dp, full outer corners, small inner ones, selected becomes a pill); `with_selection(ButtonGroupSelection::{None, Single, Multi})`, `with_size(IconButtonSize)`, `with_on_click(Fn(usize))`, `with_on_change(Fn(&[usize]))`; arrows/Home/End; `Toolbar` or `RadioGroup` roles. |
| `Md3SplitButton` | `new(label, menu_name)` | `SplitButtonVariant::{Filled, Tonal, Outlined, Elevated}`; 2 dp gap, 4 dp inner corner that goes to 12 dp when pressed, 48 dp menu button that becomes a circle when open; `with_on_click`, `with_on_menu_toggle(Fn(bool))`, `set_expanded`; arrows switch the focused half; `Group` role with two `Button`s (the menu one with `expanded`). |
| `Md3List` | `new(name, Vec<ListItem>)` | 1/2/3-line items (56/72/88 dp) with `ListLeading::{Icon, Avatar}`, `ListTrailing::{Icon, Text}`, overline and two-line supporting text; `with_selection(ListSelection::{None, Single, Multi})` with `secondary_container` on the selected one; arrows skip disabled items; `List`/`ListItem` or `ListBox`/`ListBoxOption` roles. |

```rust,no_run
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

let progress = ProgressController::default();
progress.set_value(0.4);
let mut root = FlexContainer::col();
root.add_child(Md3LinearProgressIndicator::bound("Download", progress.clone()).with_wavy(true));
root.add_child(Md3LoadingIndicator::new("Loading").with_variant(LoadingIndicatorVariant::Contained));
root.add_child(Md3TooltipBox::new(
    Md3BadgedBox::new(
        Md3IconButton::new(Md3IconPaths::NOTIFICATIONS, "Notifications"),
        BadgeContent::Count(3),
    ),
    TooltipContent::plain("Open notifications"),
));
root.add_child(
    Md3ButtonGroup::new(
        "Period",
        vec![ButtonGroupItem::text("Day"), ButtonGroupItem::text("Week")],
        ButtonGroupVariant::Connected,
    )
    .with_selection(ButtonGroupSelection::Single)
    .with_on_change(|selected| println!("{selected:?}")),
);
root.add_child(Md3SplitButton::new("Save", "More save options"));
root.add_child(
    Md3List::new(
        "Contacts",
        vec![ListItem::new("Ana")
            .with_supporting("Online")
            .with_leading(ListLeading::Avatar("A".into()))],
    )
    .with_selection(ListSelection::Single),
);
WinitApp::new("Components", 800, 600).with_root(root).run()?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

At rest: the indeterminate animation (and the wave offset) advances only while the indicator appears on screen (`render` records whether the clipped area is non-empty) and, when bound to a `ProgressController`, while it is `running`; with reduced motion the indicator shows a static state (linear: 40% segment; circular: 30% arc; loading: SoftBurst held) and `tick` returns `false`. Badge and tooltip are transparent wrappers: they use the child's id, so focus, touch, layout boxes and the accessible node stay the child's; the badge and the hint enter as the `description` of that node ("described-by" relation), and the visible hint also publishes a virtual `Tooltip` node.

Known limits:

- Curved strokes (wave and arcs) are round dots overlapped every 1.25 dp (at most 480 per stroke), not a stroked path; the edge may look slightly wavy when magnified.
- The loading indicator draws vector paths in the icon atlas; the shapes are radial approximations of Compose's `RoundedPolygon`, and the global rotation is locked to the cycle (450 degrees every 4.55 s, not 360 degrees every 4.666 s) to limit the atlas to 168 paths (24 steps per morph, about 37 shape frames per second). `with_running_flag` does not wake the host by itself: the change must come from an event or from other ongoing work.
- The circular indeterminate uses its own curve (head and tail with `emphasized`, 1.333 s cycle), not Compose's exact keyframes; the linear one uses those of classic Compose (1750 ms).
- Rich tooltip without an action button and without a persistent mode; the hint does not receive the pointer. Same delay for hover and focus.
- Button group and split button: exact Compose values only in the Small size; XS/M/L/XL follow the scale of the Expressive buttons (approximation). The split chevron swaps icons instead of rotating 180 degrees. The standard group has no overflow menu.
- Lists without their own scrolling or virtualization (use inside `Md3ScrollView`), without dividers, embedded checkbox/switch or drag to reorder.
- Bottom/side sheets are in batch 3 (below); the time picker already exists (`Md3TimePicker`).
- Narrator and NVDA have not been run; a visual check against the Material site is pending.

## New components, batch 3

Third batch: navigation, search, sheets, FAB menu, floating toolbar and date range picker. Same conventions as the earlier batches (roles of the `DynamicScheme`, `UiMetrics`, `StateLayerOpacity`, host focus ring, Enter/Space, disabled ignores input, silent programmatic setters, one callback per user change, `tick` at rest returns `false`, reduced motion without frames). All dp measures are tokens of `ComponentMetrics` (`navigation`, `sheet`, `search`, `fab_menu`, `toolbar`, `date_picker`) and also come out as `--iron-comp-*` variables; the values come from the Compose Material 3 `*Tokens.kt` when published.

| Component | Constructor | Highlights |
| --- | --- | --- |
| `Md3NavigationBar` | `new(name, Vec<NavDestination>)` | short 64 dp bar (`with_tall(true)`: 80 dp); `NavigationBarStyle::{IconTop, IconStart}` (56 x 32 dp indicator with the label 4 dp below, or 40 dp pill with the icon beside it); `NavDestination::new(label, icon)` with `with_selected_icon`, `with_badge(BadgeContent)` (same geometry as `Md3BadgedBox`, `with_max_badge_count`) and `with_disabled`; the `secondary_container` indicator grows from the center by spring, one per destination; arrows move focus (skip disabled), Home/End, Enter/Space select; `select`/`set_badge` silent; `Navigation` role with `Button` destinations (`selected`). |
| `Md3NavigationRail` | `new(name, Vec<NavDestination>)` | collapsed (96 dp, 56 x 32 indicator and label below) and expanded (220 to 360 dp, `with_expanded_width`, 56 dp destinations with the label beside); width, indicator, icon and label follow the same spring; `with_menu_button(true)` toggles the state (`with_on_expanded_change`, silent `set_expanded`) and receives focus going up from the first destination; same destinations, badges and keyboard as the bar. |
| `Md3NavigationDrawer` | `standard(name, Vec<DrawerEntry>)`, `modal(name, entries, DrawerController)` | 360 dp panel, 56 dp destinations with a 336 x 56 dp indicator; `DrawerEntry::{Destination, Header, Divider}`; modal: takes no space (1 dp absolute anchor), 32% scrim, `surface_container_low` panel with 16 dp corners sliding by spring, focus scope, Escape/scrim/destination choice close (`with_close_on_select`); `DrawerController::{open, close, toggle}`. |
| `Md3SearchBar` | `new(placeholder)` | 56 dp pill (360 to 720 dp) with leading icon (`with_leading_icon`), trailing 48 dp `SearchAction::{icon, avatar}`, editable single-line text and `with_suggestions(Vec<ListItem>)` (reuses `Md3List`); opens the search view: `SearchViewVariant::Docked` (grows over the bar, 56 dp header, scrollable list up to 240 dp) or `FullScreen` (72 dp header with a back arrow); `with_on_query_change`, `with_on_submit`, `with_on_suggestion`, `with_on_action`, `with_on_expanded_change`; Enter/typing open, down arrow goes to the suggestions, Escape closes; `ComboBox` role (`expanded`). |
| `Md3BottomSheet` | `modal(base, content, SheetController)`, `standard(...)` | 32 x 4 dp handle in a 48 dp area that drags the panel; detents `SheetState::{Hidden, Peek (56 dp), Partial (half the window, `with_partial_height`), Expanded (window minus 72 dp)}`; maximum width 640 dp, 28 dp top corners, `surface_container_low`; modal: scrim, focus scope, Escape/scrim close and the drag can go to `Hidden`; standard: no scrim, the screen below stays interactive; arrows go up/down one detent, Enter/Space/click on the handle toggle partial/expanded; `with_on_state_change`. |
| `Md3SideSheet` | `modal(base, content, SheetController)`, `standard(...)` | right-hand panel of 256 to 400 dp (`with_width`), 56 dp header with title and 48 dp close button, 16 dp inner corners in the modal, slides by spring; same modal/standard semantics as the bottom sheet. |
| `Md3FabMenu` | `new(name, icon, Vec<FabMenuItem>)` | 56 dp FAB that opens a column of 56 dp pills (24 dp icon, 4 dp between items, `primary_container`) above the button, aligned to the end side (below if it does not fit); the button becomes a `primary` close circle; `with_on_select(Fn(usize))`, `with_on_expanded_change`; arrows/Home/End/Enter/Escape, focus scope, click outside closes. |
| `Md3FloatingToolbar` | `new(name, Vec<ToolbarAction>)` | 64 dp pill (horizontal or vertical) with 48 dp actions, plain or toggleable (`ToolbarAction::toggleable`), optional FAB (`with_fab`); `ToolbarVariant::{Standard, Vibrant}`; `with_expanded(false)`/`set_expanded` collapse by spring down to just the FAB; `with_on_action`, `with_on_toggle(Fn(usize, bool))`, `with_on_fab`; `Toolbar` role, `Button` actions with `toggled`. |
| `Md3DateRangePicker` | `new(year, month)` | 360 dp container, header with the period, month navigation, 48 dp weeks with 40 dp days; `primary` ends, `secondary_container` range, today outlined; the first click sets the start, the second the end (an earlier day restarts; the same day gives a one-day period); arrows, PageUp/PageDown, Home/End, Enter/Space; `CalendarLocale` as in `Md3DatePicker`; `with_on_range_change(start, end)`, `with_on_month_change`, silent `set_range`/`set_month`. |

```rust,no_run
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

let sheet = SheetController::new();
let drawer = DrawerController::new();
let mut page = FlexContainer::col();
page.add_child(
    Md3NavigationBar::new(
        "Main",
        vec![
            NavDestination::new("Home", Md3IconPaths::HOME),
            NavDestination::new("Alerts", Md3IconPaths::NOTIFICATIONS)
                .with_badge(BadgeContent::Count(3)),
        ],
    )
    .with_on_selected(|destination| println!("{destination}")),
);
page.add_child(Md3SearchBar::new("Search").with_suggestions(vec![ListItem::new("Apple")]));
page.add_child(
    Md3FloatingToolbar::new("Actions", vec![ToolbarAction::new("Edit", Md3IconPaths::EDIT)])
        .with_fab(Md3IconPaths::ADD, "New"),
);
page.add_child(Md3NavigationDrawer::modal(
    "Drawer",
    vec![DrawerEntry::Destination(NavDestination::new("Home", Md3IconPaths::HOME))],
    drawer.clone(),
));
let root = Md3BottomSheet::modal(page, Md3Text::new("Sheet content"), sheet.clone());
WinitApp::new("Navigation", 800, 600).with_root(root).run()?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Structure: sheets wrap the screen (`base`) like `Md3Modal` and paint the panel in the overlay layer with the real (scrollable) content; the modal drawer, the search view and the FAB menu use the window overlay like `Md3MenuButton`. A window overlay only exists while the widget's anchor is visible: put the modal drawer at the window root, outside scrollable areas. The animations are springs of `MotionScheme::Expressive` (indicator per destination, rail and toolbar expansion, drawer and sheet slide, search view and FAB menu opening); the bottom sheet drag follows the pointer without a spring.

Known limits:

- The containers draw no elevation shadow (levels 1 to 3 of the tokens): the hierarchy comes only from the surface tone.
- Bar and rail always show the labels (no "only on selected"), without hiding on scroll; the rail has no FAB or header slot besides the menu button. The width of the rail and of the toolbar follows the spring on every layout; the host must redo the layout while `tick` returns `true` (as it already does with `Md3AdaptiveScaffold`); the width animation has not yet had a visual check.
- Search: single-line editing without text selection, clipboard, undo, IME pre-edit or bidirectional cursor; the docked view opens over the bar (there is no separate "page" mode) and has no history.
- Sheets: the drag starts only at the handle (no nesting with the content's scroll); the final detent is the one closest to the position projected from the last displacement (there is no real velocity); the standard sheet anchors to the window, not to the parent container; the side sheet is always on the right (no RTL mirroring) and has no back button.
- FAB menu only in the 56 dp size (no medium/large), without submenus and without a scrim. The toolbar does not collapse by itself on scroll: the app calls `set_expanded`.
- Date range picker: no year selector, no text entry mode, no minimum/maximum limits, no multi-month display and no full-screen modal variant. The time picker already has the dial (`Md3TimePicker`); the keyboard input mode is still pending.
- Values not published in the Compose tokens are approximations documented in the code: 12 dp icon-label space in the drawer, partial detent at 50% of the window, drag projection (8 x the last displacement), handle opacity (40%).
- Narrator and NVDA have not been run; a visual check against the Material site is pending.

## Browser (wasm32)

`cargo check -p iron-engine-ui --target wasm32-unknown-unknown` compiles (with no
extra feature: the target chooses everything). WebGPU only. What changes on the web:

- **GPU initialization** is asynchronous (`spawn_local`), with no thread or busy
  wait; frame completion is cooperative (`gpu_completion_web.rs`), with no
  worker.
- **Clock**: `std::time::Instant` panics on wasm; the host installs
  `performance.now()` (`iron_engine_ui::time::set_clock_source`) and
  `Date.now()` (`set_wall_clock`). `iron_engine_runtime::conductor::spawn_local` /
  `set_local_spawner` run futures in the page loop.
- **Host messages** go through `iron_engine_ui::log` (`set_log_sink`); on the
  desktop they stay on stdout/stderr, on the web they go to the console.
- **Desktop-only features** (secondary windows, native panel drag,
  OS dialogs) answer "not supported" through the contracts of
  `iron-platform`; docking uses the internal MDI.
- **No system fonts**: register your own with
  `text::register_embedded_font`. The web host (`iron-host-web`) embeds Roboto.
- **Entry point**: use `iron-host-web` (`init()` + `run(app)`); the
  gallery is the example (`examples/iron-gallery/src/web.rs`). Build and local
  server: `tools/build-web.ps1` / `.sh` and `node tools/serve-web.mjs`.
- Use `default-features = false` on the web (`native-accessibility` does not exist in the
  browser: there accessibility is the DOM mirror of `iron-platform-web`).

Text input by IME, virtual keyboard, paste and copy and the accessibility DOM
mirror already exist. Still pending are the check with a real IME and
screen reader and the emoji font (no emoji on the web).
