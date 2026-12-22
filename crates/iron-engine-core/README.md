# iron-engine-core

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `md3-icons` (Material Symbols catalog), `md3-fonts` (embedded text fonts), `iron-layout` (flexbox and grid layout), `iron-semantics` (widget identity, geometry and the accessibility tree, re-exported).

Common base of Iron Engine UI that **needs no GPU, window or native
accessibility adapter**. It compiles for `wasm32-unknown-unknown`.

```text
cargo check --target wasm32-unknown-unknown -p iron-engine-core
```

## What is here

| Module | Contents |
| --- | --- |
| `core::graph`, `core::prop` | reactive graph (`Signal`, `Computed`, `Effect`, `Scope`/`Owner`, `batch`, `untrack`, `stats`), `Prop<T>`, `Bind<T>`, `Watch` |
| `core::reactive` | `WidgetWakeBinding` and the re-export of `DisposableSubscription` (`Signal` is now the graph's one) |
| `core::coords`, `core::error`, `core::host_window` | logical and physical points/sizes, `UiError`, `HostWindowId` (in place of `winit::WindowId`) |
| `core::widget` | `Widget` trait, `WidgetId`, tree layout/painting, `TextDrawCommand` |
| `core::interaction`, `core::accessibility` | focus, pointer, capture, semantic tree (`AccessibilityTree`, no accesskit) |
| `core::conductor`, `core::diagnostics` | `MainContext`, `HeadlessHost`, `RemoteSignal`; frame diagnostics |
| `layout`, `css` | layout engine over `iron-layout`, CSS flexbox/values/queries/variables |
| `js`, `html5` | `DomEvent`, observers, HTML5 models |
| `text` | shaping/measuring with swash, CPU glyph atlas, line breaking, graphemes, `FontDiscovery` |
| `scene` | neutral scene: `PaintCommand`, `Affine2`, `GpuPrimitiveInstance`, `MaterialStyle`, counters |
| `lifecycle`, `pacing`, `gestures`, `recovery` | window state machines, deadlines, touch gestures, GPU recovery |
| `time` | portable monotonic clock (`Instant`, `ClockSource`) |

`iron-engine-ui` re-exports everything at the old paths
(`iron_engine_ui::core::…`, `::layout`, `::css`, `::text`, `::js`, `::html5`,
`::render::{Affine2, PaintCommand, …}`, `::window::{lifecycle, pacing, …}`).

## Build rules

- The docking model lives in `iron_engine_core::docking`; the widget tree only knows the `impl From<InvariantError> for UiError` (`core::error`).
- No `wgpu`, `winit`, `accesskit`, `raw-window-handle` or `iron-platform-windows`
  in `Cargo.toml`; no `cfg(target_os)` in the code. The
  `tests/portable_boundary.rs` test and the `wasm-check` CI job protect this.
- `std::time::Instant` and `SystemTime` are forbidden by `clippy.toml`
  (`disallowed-types`); only `src/time.rs` touches them.
- `unsafe` stays forbidden; `unwrap`/`expect`/`panic` are denied by the workspace.

## Reactivity

The widget path is the `core::graph` graph, push-pull like Reactively/Leptos:

- `Signal<T>` is the engine's only signal. `Signal<T>`, `Computed<T>` and `Effect` are `Copy` handles into a per-thread arena (index + generation, no `Rc` per signal). Reading inside a `Computed` or `Effect` registers the dependency. `set` always notifies; `set_if_changed` is silent on an equal value.
- `set` marks the direct dependents dirty and the rest "check"; reading a `Computed` updates it on demand and recomputes only if some source really changed. A diamond never shows an old/new pair and each node runs once per change. `batch(|| …)` defers the effects until the end of the outermost batch.
- `Scope` (also `Owner`) owns the nodes created inside `scope.run(..)`; dropping the scope frees everything and the handles become "dead": `get` returns `T::default()`, `try_get` returns `None`, writes are ignored and the access counts in `stats().dead_accesses`. There is never a panic. `Signal::new_in(&owner, v)` creates a signal in an explicit owner; `Signal::new_unscoped` belongs to no owner. Freeing happens outside the runtime borrow, so a value's `Drop` can touch the graph.
- Named signals (`Signal::named`) can be saved with `snapshot_named()` and restored with `restore_named()` (pending values for signals not yet created), with `StateCodec` for bool, char, integers, floats, `String`, `Option` and `Vec`. It is the base of the stateful reload of iron-dev.
- Cycles: reading a `Computed` from inside itself returns `None`; an effect that retriggers itself is cut after `MAX_EFFECT_RERUNS` (100) runs per flush. `graph::stats()` counts `computed_runs`, `effect_runs` and `cycles` for count-based tests.
- `Prop<T>` (`core::prop`) is the widget property: `Fixed`, `Signal`, `Computed` or `Derived(closure)`. `get()` tracks by itself; `try_set` writes to writable sources. `From<T>`, `From<&str>`, `From<Signal<T>>` and `From<Computed<T>>` make constructors accept any of them.
- `Bind<T>` is the reactive owner of a dynamic widget property (a `Scope` and an effect). A real change stores the value, calls the host notifier (`set_wake`) and the widget applies it with `apply`/`take`; `write` writes back without echo. `Watch` does the same without a value, for keys and structural inputs.

Limits: the graph belongs to the UI thread; other threads use `RemoteSignal`, which carries only the node key. `get()` requires `T: Clone + Default`; `set_if_changed` and `Computed` compare values and require `T: PartialEq`. A `Computed` created outside any `Scope` lives until the end of the thread.

## Retained layout and dirty marks

The layout tree lives between frames. What changes for whoever writes widgets:

- **`LayoutEngine`** keeps the nodes of the previous pass. `layout_widget_tree` (and `render_widget_tree`) call `begin_pass`; each `create_flex_node`, `create_text_node`, `create_height_measured_node`, `new_leaf_node` or `new_container_node` reuses, **in creation order**, the node of the previous pass. Nothing is written to the layout tree until `compute_layout`: there only what differs (style, children, measure context) is written, the engine invalidates the node and its ancestors, and nodes nobody asked for are removed. Untouched nodes keep their cache; a frame with no change solves nothing (`solves == 0`, `solves_skipped == 1`).
- **What the widget must call.** Keep creating the node in `layout` as before, always in the same order. To change the style of an already created node (scroll margin, a child's flex) use `engine.node_style(node)` and `engine.set_style(node, style)`: the "requested" style is what the engine compares. For loose nodes use `new_leaf_node(style)` / `new_container_node(style, &children)`. There is no direct access to the layout tree.
- **Measured height.** `create_height_measured_node(style, ctx, closure)` takes a closure the engine cannot compare, and so treats the node as changed on every pass. Prefer `create_keyed_height_node(style, ctx, key, || closure)`: `key = layout_key(&(&text, &error, …))` must change whenever something captured by the closure changes (the engine already tracks the UI metrics). With the same key the closure is not even built and the node stays clean. The closure must be pure.
- **Measure answers in memory.** The engine keeps the last answers of each measure (known sizes + available space); `LayoutStats::measure_calls` counts the questions asked of the layout engine, `measure_evals` those that really evaluated the measure.
- **Dirty marks (`core::dirty`).** `DirtyFlags` is an `Rc<Cell<u8>>` per widget with `Dirty::LAYOUT`, `PAINT` and `TEXT`. A new widget starts with everything dirty. `Bind::marking(flags, kinds)` makes the `Bind` mark the owner widget when the value really changes; the `Md3Text` signal and `FlexContainer::add_child*` also mark. `as_any_mut`/`downcast_mut` count as "everything changed". Painting clears `PAINT`/`TEXT` when it draws; the widget's `layout` clears `LAYOUT`. Propagation to the ancestors is done at query time (`Widget::layout_clean`: the container is clean when it and all its descendants are), with no pointer to the parent.
- **Retained layout contract (optional).** A widget that implements `dirty_flags`, `retained_layout() -> true` and `layout_clean` promises that the result of `layout` depends only on its own state and that **every** change of that state after mounting marks `Dirty::LAYOUT` (directly or through `Bind`/subscription). In return, `LayoutMemo::recall` lets `layout` return the previous node without asking the children, and the engine skips the whole subtree (`reuse_span`; counters `subtrees_reused`, `nodes_skipped`). `FlexContainer` and `Md3Text` already honor the contract; a container is skipped only if **all** its descendants honor it. The contract does not hold for `pub` fields changed from outside: change `style`/`children` through `downcast_mut` (which marks) or call `mark_dirty(Dirty::LAYOUT)`.
- **Scrolling without layout.** `Widget::child_paint_offset()` adds a paint-only offset to the origin of the children (geometry, painting, hit boxes and event dispatch). `Md3ScrollView` uses it instead of a negative margin: scrolling redoes no node. Wrappers that expose `children()` of an inner widget must forward the method.
- **A scroll does not ask the content again.** A widget that scrolls marks itself through `ScrollMarks` (`mark`), and asks, ticks and lays out its content inside `ScrollMarks::inside`: the idle and clean records of the content outlive its own scroll, and nothing else's. When only a scroll happened, the boxes of the content are moved instead of collected (`Widget::scroll_marks`, `LayoutStats::boxes_moved`), and the widgets that answer `ignores_position() -> true` are not given `prepare_layout` nor `update_layout_boxes`. The default is `false`: a widget gets its boxes on every layout. A parent hands them down with `prepare_child` and `place_child`. What follows an offset from inside the content (a `ScrollState` read in `tick`) must mark itself with `Dirty::TICK` from `ScrollState::observe`.
- **Counters.** `LayoutEngine::stats()` returns `LayoutStats` (`passes`, `nodes_synced`, `nodes_created`, `nodes_reused`, `nodes_changed`, `nodes_removed`, `nodes_laid_out`, `measure_calls`, `measure_evals`, `solves`, `solves_skipped`, `boxes_moved`, `nodes_painted`, `nodes_paint_dirty`, `subtrees_reused`, `nodes_skipped`); `.since(before)` measures an interval. The host adds the deltas into `WorkCounters::layout`. `set_retention(false)` reproduces the previous behavior (tree rebuilt every pass), only for comparisons.

Limits: the widget traversal (`layout`, `prepare_layout`, `update_layout_boxes`, painting) is still O(widgets) per frame; what became O(dirty) was the layout resolution and, in subtrees that honor the contract, node creation. (The sections below take out of the traversal what the contract allows.)

## Zero work on a static screen

The retained contract gained two pieces, and the host now uses them as the default path:

- **Animation scheduler.** `Dirty::TICK` (set by any mark) says the widget may need `tick`. `tick_child(widget, dt)` skips idle ones (`Widget::tick_idle`: no mark since the last `tick` that returned `false`, cached by mark counter in containers) and, when `tick` returns `false`, leaves the widget idle until the next mark. Containers and the host call `tick_child`, not `tick` directly. `dirty::invalidate_ticks()` is the global signal (reduced motion, theme): every widget is visited once.
- **Paint-only frame.** If the root is clean (`layout_clean`), the engine still holds the converged layout for the same size and context (`LayoutEngine::reuse_frame`) and the fonts did not change, `render_widget_tree` does not run `layout`, the geometry map, `prepare_layout` or `update_layout_boxes`: only painting walks the tree (`LayoutStats::frames_reused`; `WorkCounters::layout_reused`).
- **Reduced motion** is pushed to the tree when it changes or when a new widget was born (`WidgetId::allocated()`), not every frame.
- **Pointer.** `InteractionManager::on_cursor_moved` only asks the capturing widget (`active_capture_widget`, one traversal) while a button is pressed or a capture is active; moving the mouse over content that does not react costs the hit-test (`CursorMoveWork`).
- **Handled events mark the target.** The default dispatch (`dispatch_event_to_target`) marks `Dirty::PAINT` on the widget that returned anything other than `Ignored`: a hover change marks only the old target (`PointerLeave`) and the new one (`PointerEnter`).

To write a widget that takes part (a leaf): keep a `core::dirty::Retained`, use the `retained_leaf!(field)` macro inside `impl Widget` (it implements `dirty_flags`, `retained_layout`, `layout_clean` and `tick_idle`), at the start of `layout` call `field.recall(engine, ctx, &style, key)` and at the end `field.record(engine, start, node, ctx, &style, key)` (`start = engine.slot_cursor()` before creating the node), and **mark** (`field.mark(Dirty::LAYOUT | Dirty::PAINT)`) in every `&mut self` method that changes what `layout`, `render` or `tick` read: setters, `toggle`, `set_*`, `Bind::marking(field.handle(), ..)` for reactive properties. Inside `tick`, mark `Dirty::PAINT` (`tick_child` also marks). Containers use `RetainedContainer` + `retained_container!(field, children)`; `layout` calls `field.clean(&children)` before `recall`. A cloned `Retained` is born dirty and without annotation, and never shares "clean" state with the original. Whoever stays outside the contract remains correct: it is traversed and redone as before and keeps its ancestors from being skipped.

## Retained painting and zero copy

- **`TextDrawCommand::text` is `DrawText`**, an `Arc<str>` that behaves like a `String` (derefs to `str`, compares with `&str`/`String`, prints the same). `TextDrawCommand::text(..)` accepts `IntoText`: `&str`, `String`, `&String`, `Cow<str>`, `Box<str>` and `Arc<str>`. Cloning a command (scene, cache, damage) copies a reference count; a widget that keeps the label as `Arc<str>` emits it every frame without allocating. `DrawText::empty()` is shared (icons do not allocate).
- **`PaintCache` (`core::paint_cache`).** The host keeps the buffers of the previous frame and, for each retained widget, the range it occupied. On the next frame a clean widget (without `Dirty::PAINT`/`TEXT`), in the same rectangle and clip, with the same theme (`ThemeManager::revision()`), copies the range (a `memcpy` of the instances; text commands by reference count) instead of calling `render`/`render_text`: no allocation, no computation. Only dirty widgets generate (`PaintStats::widgets_generated`, `bytes_generated`; the rest is `widgets_reused`, `bytes_copied`). If **no** widget was marked since the previous paint and the layout was reused, the traversal does not even run (`frames_skipped`); the buffers of the previous frame stay exact.
- **Paint contract.** A retained widget promises that `render` and `render_text` depend only on its own state, the rectangle, the clip and the theme, and that every change of that state marks `Dirty::PAINT` (or `TEXT`). `layout` must not change what `render` draws without marking. The cache only applies to flat frames (without `requires_ordered_paint`); transformed widgets and ordered scenes paint everything as before. `WinitApp::with_retained_paint(false)` turns the cache off for comparisons: the result is the same commands.
- **`walk_semantic` / `find_widget`** walk the semantic tree without the `Vec` of `semantic_children()`.

Limits: copying the clean ranges is still O(total) in bytes (a `memcpy`), and the upload to the GPU rewrites the whole instance buffer; generation and allocations are what now follow what changed. In ordered scenes (`PaintCommand::Paint`) each widget still copies its instances into vectors of its own.

## Portable clock (`iron_engine_core::time`)

`std::time::Instant::now()` panics on `wasm32-unknown-unknown`. The
`iron_engine_core::time::Instant` reads a `ClockSource` installed exactly once:

```rust
use iron_engine_core::time::{set_clock_source, ClockSource, Duration, Instant};
use std::sync::Arc;

struct PerformanceNow; // on the web host: performance.now()
impl ClockSource for PerformanceNow {
    fn now(&self) -> Duration {
        Duration::ZERO // replace with the real host reading
    }
}
let _ = set_clock_source(Arc::new(PerformanceNow));
let t0 = Instant::now();
let _elapsed = t0.elapsed();
```

- On native targets the default is `std::time::Instant` anchored at the first
  read (the same monotonic clock as before).
- On `wasm32` the default is a clock fixed at zero (nothing panics; time
  just does not advance) until the host calls `set_clock_source`.
- The source can only be installed before the first read.

## Font discovery (`text::FontDiscovery`)

The core never scans the file system on its own.

- `FontDiscovery::load_system_fonts(&self, db)` adds fonts to the fontdb
  database and `FontDiscovery::platform()` reports the `FontPlatform`
  (`Windows`, `Apple`, `Android`, `Other`), which picks the tables of
  preferred families (they used to be `cfg!(target_os)`).
- The host installs its own with `text::install_font_discovery(Arc<dyn FontDiscovery>)`
  before the first measured text. A web host registers embedded fonts
  (`register_embedded_font`) and leaves `load_system_fonts` empty.
- After `load_system_fonts`, the database drops the Apple families (SF,
  New York, SF Symbols, "System Font", `.AppleSystemUIFont`), whatever the
  `FontDiscovery` is: the project's font policy (rule 2) forbids using them.
- Without an installation, `DefaultFontDiscovery` applies: platform read from
  `std::env::consts::OS` (empty on wasm, hence `Other`) and **no disk
  scan**, unless the `system-fonts` feature is on (it enables
  `fontdb/fs`, `memmap` and `fontconfig`). `iron-engine-ui` enables that feature, so
  the desktop still finds the system fonts without configuration.

## Per-run telemetry (`core::telemetry`)

`TelemetryRecorder` keeps a whole run and exports it as an
`iron-telemetry/1` JSON document (hand-written, no crates) with a `planning`
section of performance, usability and stability findings. It is optional: the host only
records when it receives a recorder (`WinitApp::with_telemetry`), and the recorder has
no timer or per-frame work of its own, so a still screen creates no
records. Raw events stay in a ring buffer (50,000 by default; the
dropped ones are counted). Keys become a category, committed text becomes
a length and the target is described by type, role and label, never by the value.

```rust
use iron_engine_core::core::telemetry::{Area, FrameCause, Severity, TelemetryRecorder};

let telemetry = TelemetryRecorder::new("my-app", "1.0.0");
telemetry.set_known_pages(&["home", "settings"]);
telemetry.record_navigation("home");
// The host calls these from the real events and frames:
telemetry.key_down(9, false, false, None, true); // Tab: only "navigation" is kept
telemetry.frame_begin(None);
telemetry.frame_end(None);
telemetry.note_cause(FrameCause::Resize);
telemetry.record_issue(Severity::Warn, Area::Stability, "example", "host warning");
let json = telemetry.to_json();
assert!(json.starts_with("{\n  \"schema\": \"iron-telemetry/1\""));
assert!(telemetry
    .findings()
    .iter()
    .any(|f| f.id == "ux.pages_never_visited"));
```

`set_on_finish` receives the document exactly once, on the first `finish`; the
application decides where to write it.

## Features

- `gpu-pod` (off): `GpuPrimitiveInstance` also derives `bytemuck::Pod` and
  `Zeroable`, needed only by the GPU backend (`iron-engine-ui` enables it).
- `system-fonts` (off): see above.
- `testing` (off): `iron_engine_core::testing`, the paint helpers (`paint`,
  `frame`, `container_of`) that the tests of the crates drawing widgets share.

## Known limits

Widgets and docking stay in `iron-engine-ui`, and several `pub(crate)` items had to
become `pub` for the facade to reach them.
