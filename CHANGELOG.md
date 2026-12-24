# Changelog

All notable changes to Iron Engine UI are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
semantic versioning (before 1.0, a change of the middle number may break the
public API).

## [0.6.1] - 2026-12-24

### Added

- `read_metrics` tells the graphics API and the adapter that draw
  (`iron.gpu.device`): an app that asked for one and got another shows it.
- `inspector::audit_tree` audits the accessibility tree itself, so it knows what
  scrolls and which parts belong to one component. With it come
  `AccessibleNode::whole_bounds` and `AccessibleNode::transform_geometry`.
- `AccessibleNode::with_finger_area`: a component that handles touch for its
  own parts can say what area a finger reaches.
- `VirtualItemProvider::is_activatable`: a virtual list can say which of its
  items have an action.
- The driver version is reported with Direct3D 11 too (`Gpu::driver_version`).
- `DomEventKind::wheel_travel`: how far a wheel turn moves a scroll offset, for
  components that scroll or zoom by themselves.
- `iron_gpu_d3d11::Gpu::with_debug_layer` opens Direct3D 11 with the system's
  debug layer, and `Gpu::take_debug_messages` gives what it says about each call.
- `iron test --no-time-limits` leaves out the milliseconds of `assert_perf`, and
  says which, for a machine that does other work meanwhile.

### Fixed

- The panel of the developer tools (`devtools`) had its title in Portuguese.
- A row whose content is wider than the row has a scrollbar of its own, and
  was visited again on every scroll of the page even out of sight. It is now
  moved with the rest.
- A recording of component times that was turned off while another check ran
  could turn itself on again.
- The mouse wheel goes the same way everywhere. It was reversed in the code
  editor, the document editor, scrolling tabs, the open search view, the years
  of the date picker, the wheel pickers and menus taller than the window; and
  turning it up now zooms in on images, charts and 3D scenes. With the code
  editor, the years or a docking tab bar at their edge, the page scrolls.
- Web view on Windows: no event reaches the app after `Closed`, and a view
  dropped while it starts reports nothing more.
- Declarative screens in TOML: dotted keys and table headers follow the same
  nesting limit as arrays and inline tables. A small malformed file could end
  the program.
- A font file that measuring text cannot work with (a table it depends on is
  missing, a value is out of range) is refused when it is loaded, instead of
  failing while text is measured. So is one whose character table points past
  the end of the file.
- Date and date range pickers: a screen reader meets the month and its arrows
  before the days.
- Diff view: only folded runs are announced as an action, and a finger just
  beside a fold opens it.
- A finger reaches more of the small controls, which look the same: compact
  tabs, docking tabs and their close button, the title bar buttons of internal
  windows and the buttons of a status bar. The buttons of a connected group are
  at least 48 dp wide.
- Tabs: the close button of a tab scrolled out of view keeps its real place for
  assistive technology.
- Rich text with nothing to read, such as a lone rule, is no longer a Tab stop.
- Markdown editor: the lines of a wrapped toolbar no longer touch.
- The first color emoji sends only its own rows to the graphics card.
- Direct3D 11: a texture the effects read is let go before it is drawn to again,
  instead of being left for the system to take away.
- Accessibility audit: no more notes about content that can be scrolled to,
  rows cut by the edge of their list, links inside a sentence, parts of one
  component taken for Tab stops, or borders a control does not need. Icons are
  measured against the surface they are drawn on.
- Telemetry: a frame that only changes opacity, effects, a material, a texture
  or a vector drawing is no longer reported as one that changed nothing, and
  the opening of a page is no longer judged as rest. Geometry sent for canvases
  and charts counts as an upload, a renderer made on first use is not called a
  rebuild, and slow job frames name their page.
- MCP `diagnose`: what comes from telemetry carries its unit.
- Layout: everything inside a container that was hidden (`Display::None`) comes
  back when it is shown again, and what is attached to a tree already laid out
  gets its boxes. Content more than one level down could stay with an empty one.
- Windows: the stack of a thread that does not answer is copied by the system,
  so a page that cannot be read no longer ends the program.
- A container that scrolls because its content overflows tells assistive
  technology how far it goes, obeys its scroll actions and brings a child out
  of sight into view. It stays out of the tree while everything fits.
- Carousel: its pages are a scroll range for assistive technology, and Page Up
  and Page Down change the page.
- Standard sheets: the open sheet is a panel beside the page for assistive
  technology, no longer the parent of the page. Its handle and close button are
  read from the tree (`AccessibilityTree`), in the panel, and no longer from
  the sheet's own `virtual_accessibility_nodes`; what is below the window is a
  scroll range, and scrolling down opens the sheet further.
- Navigation bar, rail and drawer: the badge is drawn over the icon, not under
  it.
- Status bar: a button no longer passes the lower edge of the bar.
- Gallery: chart pairs share the line and fill it at every width, scrollbars no
  longer cover the border of a control, and images, cards and toolbars keep
  within the page on a phone.
- Third-party libraries updated to the releases that carry their own
  corrections, `serde_json` 1.0.157 among them (now the minimum we ask for).
- Dependencies nothing used are gone, and the crates for Windows ask for the
  runtime only when built for Windows.
- Documentation, comments and examples that were still in Portuguese are in
  English.

## [0.6.0] - 2026-12-22

One theme can now give an app a different character, screens may load only
when they are needed, glass behaves like a lens, and an app under test tells
much more about itself. The gallery is a crate of its own:
`cargo install iron-gallery`.

### Added

- Visual profiles: a complete look made of seven independent facets (shape,
  surface, measures, anatomy, motion, material, typography).
  `VisualProfile::md3_default`, `md3_glass`, `md3_crisp` and `md3_minimal` come
  with the library, and any mixture is a profile too (`with_facet_from`). One
  line changes the whole app (`DesignConfig::with_profile`) or one part of it
  (`ThemeOverride::with_profile`); local values still win over a profile.
- Glass optics: the width of the curved rim apart from its depth
  (`GlassOptics::lens_width`), colors that part in it (`dispersion`), a rim
  sharper than the blurred body (`clarity`), `magnify`, light all around the
  edge (`rim`), a thin dark line (`edge_shade`), light that spills in from the
  surroundings (`spill`), light gathered inside (`volume`), a shadow drawn by
  the material in the color of the light it lets through (`GlassShadow`) and
  an adaptation that compresses the backdrop into the readable range instead
  of cutting it (`compress`). `GlassTuning` has `with_dispersion`, `with_rim`
  and `with_shadow`. Both graphics backends draw them.
- `MaterialStyle::lens`, and `ComponentAnatomy::held_handle`: with
  `HeldHandle::Lens` (the `MD3Glass` profile) the handle of a slider, a range
  slider and a switch turns into a clear lens while it is held, stretches as
  it moves, and the indicator of a navigation bar travels as one.
- Interactive glass (`Md3Material::with_interactive`) swells a little while
  its light is on.
- Deferred loading. `Md3Deferred` takes what asks for its build
  (`DeferTrigger`: `Visible`, `VisibleWithin`, `Immediate`, `Idle`,
  `Interaction`, `Hover`, `After`, `When`), a separate trigger that only
  starts the background job (`with_prefetch`), a placeholder, a loading widget
  that never flashes (`with_loading`, `with_loading_delay`,
  `with_min_loading`), a job that may fail, with an error state that can try
  again (`try_background`, `with_error`, `DeferRetry`), and its state as a
  signal (`DeferState`). `RouterView::with_async_screen` loads the data of a
  screen off the UI thread, with `with_pending`, `with_load_error` and
  `Router::prefetch`. A block that loads is announced to screen readers.
- `iron_router::ui::entry_scroll(name)`: a screen opened again with Back or
  Forward opens where the user left it. `NavState::remembers(id)` says whether
  the timeline still holds an entry.
- Windowless mode, for tests and automation where no one looks at the
  screen. `WinitApp::with_headless(true)`, or `IRON_HEADLESS=1` in the
  environment (which wins), keeps every window hidden and draws into a texture
  that captures and comparisons read, with both graphics APIs.
  `iron test --headless` sets it for the app it launches.
- A graphics backend contract: what every backend must draw, the only things
  it may refuse, and how it declares what it offers
  (`iron_engine_core::scene::backend_contract`,
  `WinitApp::graphics_capabilities`). A conformance suite checks both backends
  against it.
- Loads that end well: `Resource::load_with_retry` with `Retry`,
  `Resource::load_with_timeout`, `Resource::status` and `LoadStatus`
  (`Loaded`, `Failed`, `Rejected`, `Cancelled`, `TimedOut`).
- Conductors tell what they are doing and how they ended:
  `ConductorInfo::busy_for`, `ConductorHandle::on_end`, `ended_conductors` and
  `EndReason`. `ConductorGuard::stop_now` and `detach_now` stop after the
  message in course and drop the queue; `stop` and `detach` still run it.
- `TaskGroup::cancel_and_join`, `join`, `join_with_deadline` and `running`,
  `running_jobs()` and `wait_for_cancelled_jobs(limit)`: wait until jobs really
  stopped, with the names of those still running. `Reply::wait_timeout` waits
  without giving the reply up. Closing a window app waits up to 1 s for the
  cancelled jobs.
- `MainHandle::coalesced`, `RemoteSignal::with_capacity`,
  `RemoteSignal::stats` and `DrainReport::past_budget`.
- `Signal::mark_secret` and `Prop::mark_secret`: a secret never leaves the app
  through a state capture. Password and sensitive text fields mark the signal
  they write to.

For agents, tests and diagnosis (the MCP server and the `inspector` feature,
both off by default):

- Every widget knows the line of the app that created it
  (`WidgetId::origin`); `inspect_tree` shows it and can keep one file's
  widgets.
- A component catalog for agents: `iron://ui/catalog` and
  `iron://ui/catalog/<Name>`, with constructors, properties, events, accepted
  values and an example.
- App state: `lifecycle` has `list_state`, `save_state`, `restore_state` and
  `diff_state`. With a router the navigation is part of it, so a state
  captured where a defect was seen reproduces it from another screen.
- A revision of the UI for clients that share an app: every tool that acts
  takes `if_revision`, and a call decided on a structure no longer on screen
  is refused with nothing done. `run_script` takes `atomic`.
- `inspect_reactive`, `inspect_conductors`, `observe_causality` and
  `inspect_cleanup` show the reactive graph, the actors, which action or load
  is behind each frame, and what a screen left behind.
- `inspect_tree` views `paint_check` (does the screen show something old, and
  which widget) and `timing` (what each component costs).
- The UI thread stuck is reported while it happens, with its cause and, on
  Windows x86-64, its stack (`read_faults`, `diagnose`; `observe::watch_hangs`).
- `read_metrics` has the stages of each action until the screen, deferred
  blocks, pipelines and memory by owner; `diagnose` names what is stuck, what
  ignored a cancel and what keeps growing. `compare_metrics` keeps reference
  sets and says so when two runs cannot be compared.
- `iron test` runs a script once for each page (`"page": "*"`), saves values
  between steps and accepts `expect_error`. `inspect_audit` takes `fail_on`,
  `capture_compare` takes `record_missing`, and
  `read_platform_accessibility` takes `check`: what the screen reader receives
  against what the widgets declared.

### Changed

- Internal work across layout, painting, text and start-up. The changes that
  reach code written by apps are listed here.
- The map of widget rectangles is `LayoutBoxes`: a widget that implements
  `prepare_layout`, `update_layout_boxes`, `handle_global_shortcut` or
  `collect_overlay_hit_boxes` takes `&LayoutBoxes` (in the prelude) instead of
  `&HashMap<WidgetId, LayoutRect>`, and an empty one is
  `LayoutBoxes::default()`.
- `CssValue` formulas are built by functions: `CssValue::min_of(values)`,
  `max_of(values)`, `clamp(min, preferred, max)`, `sum(a, b)` and
  `difference(a, b)`. Code that built or matched the variants `Min`, `Max`,
  `Clamp`, `Add` and `Sub` has to change; `parse` and the plain units do not.
- `Md3Text` built from a fixed text makes its signal when `signal()` is first
  called. Before that, reading `text()` inside an effect or a computed is not
  tracked: call `signal()` to follow it.
- A widget inside a scrolled content whose `tick` reads the offset of a
  `ScrollState` without a mark must mark itself from `ScrollState::observe`.
  `Widget::ignores_position` (default `false`) is for widgets that need
  nothing from their place in the window.
- `KeyedList`: items that share a key are matched where they are, then in
  order.
- `LayoutEngine::reuse_slots` and `slot_serials` gave way to `span_since` and
  `reuse_span`. A component lays out a child with `child.laid_out(engine, ctx)`,
  a new provided method of `Widget`; `child.layout(engine, ctx)` still works.
- `Resource::load` returns `Result<(), LoadError>` instead of `bool`. A load
  the executor refuses changes nothing on screen.
- `AsyncState` has a new first state, `Idle` (nothing asked yet), which is now
  the default; `Loading` only means that a load is in flight.
  `Resource::cancel` puts the state back to what it was before the load.
- `GlassVariant::Regular` and `Clear` look different: less blur and tint, a
  wider lens, a visible rim and their own shadow. Text over `Regular` keeps
  its contrast of at least 4.5:1; `Clear` is for photos and video, with your
  own care for what is written on it. The lens goes up to 48 dp (24 before).
- With continuous corners, a shape with round ends (a pill button, a switch,
  a slider handle) is a capsule or a circle; it was a softened box.
- A round slider handle stops inside the box at both ends of the track.
- The stored format of `iron-gpu-cache` changed: what an older version stored
  is dropped and written again, once, and `checksum` gives other values.
- `iron.input.latency` and `assert_perf` `max_action_ms_p95` end at the screen
  where the system has a refresh clock (Windows), and `ends_at` says which. The
  host counts from the oldest input a frame answers.
- MCP: `guardian_report` became `inspect_cleanup`, and `animation_seek`,
  `animation_speed` and `animation_pause` became `animation_control` with an
  `action`.

### Fixed

- A column with a maximum width gets the height of the lines its text wraps to
  at that width. Its height was the one of the text in the wider room around
  it, so the last line of a chat bubble could be cut.
- A widget that answers with the id of the one it wraps (`Md3Inplace`) lost
  its own hit area once both were out of sight: each now keeps its own record
  in the paint cache.
- A list whose rows changed order right after new rows came in could stay
  painted in the old order until something else changed.
- Dropping an inline `Conductor` closes it: its handles refuse new messages
  and pending replies resolve as dropped. They were accepted and never ran.
- A GPU completion worker that dies by a panic wakes the host, which starts
  the device recovery at once instead of at its next event.
- The documentation of `GraphicsApi::Direct3d11` said it had no extended
  dynamic range; it has had it since 0.5.0. It lacks GPU timing instead.
- A frame capture could fail now and then with "Error occurred when trying
  to async map a buffer": every frame submitted while the copy waited asked
  the GPU to map it again, and the refused second request could answer in
  place of the first. The map is now asked once.
- The Vulkan pipeline cache kept only the pipelines of the first frames when
  the window was simply closed: those created later (effects, vectors,
  video, on first use) were written only when the window hid or the app
  was suspended. The host now saves again whenever more pipelines were
  compiled, and skips a write of bytes already stored.

- Animated values, popover controllers and the pieces of an animated text
  no longer keep their signals after they are dropped. Values made with no
  owner current (during a layout, in an event) were never freed: each visit
  of the animated text page left about 600 signals behind. The motion values
  of a group and a popover controller now own their signals and free them
  with their last clone.
- A `Resource` answer and a `RemoteSignal` write no longer depend on a free
  place in the UI queue: with the queue full the write used to wait for
  another write to push it, and the answer of a load could be lost.
- The data and the state of a `Resource` change in the same batch.
- `RemoteSignal::update` no longer grows without limit while the UI thread
  does not drain: past the capacity it answers `MailboxError::Full`.
- Sustained work on the urgent lane no longer stops timers, listeners and the
  normal lane: each gets one turn per drain.
- Days of the neighboring month are readable in the calendars.
- `compare_metrics` with action `measure` refuses to run while the clock of
  the app stands still. It never answered.
- `Md3TreeGrid` on a narrow screen: the columns of a fixed width took all the
  room and the tree column had none, so its text was gone. Every column now
  keeps its minimum width and the wide ones give room.
- `Md3SearchBar` never gets wider than its parent. In one narrower than its
  own minimum, the end of the bar, with its last action, was off the screen.
- An animation could hardly advance while something else kept asking for
  frames that the display did not take at once (a wait over MCP, for one): the
  window painted without the step it had put aside. The frame now takes that
  step first, in secondary windows as well.
- `paint_check` no longer reports a shape or a text that is less than 0.05 dp
  from where a new painting puts it, the tolerance it had for boxes.
- `wait_for_idle` names who still asks for frames when the app does not come
  to rest.

## [0.5.0] - 2026-12-20

### Added

- Web: a page can take over the notices of the library (no WebGPU, a GPU that
  does not start, a panic) with the cancelable `iron:notice` event, no Rust
  needed.
- The web gallery shows its outline and the progress of the download while it
  opens, says when the connection is slow, and says at once why it could not
  start, with a way to try again.
- The web builds run `wasm-opt` in a way that also makes the download smaller,
  not only the file.
- MCP: `read_metrics` gives everything the app knows about itself with
  OpenTelemetry names and units (also as OTLP/JSON, and as the resource
  `iron://ui/metrics`); `diagnose` lists each problem with its evidence, where
  to look in the source and the call that proves the fix; `compare_metrics`
  tells whether a change made the app better beyond the noise.
- `assert_perf` budgets for private memory, GPU memory and share of the
  process, caches and allocations per frame.
- `ProcessMetrics::sample`, `gpu_usage` and `watch_low_memory`: what the system
  counts for the process, asked from inside it.
- `guardian::Cache` and `register_cache`: one inventory of what the caches
  hold, their limits and hits.
- `Observer::metrics`, `Observer::duration` and `MetricSet`: metrics in the
  model of OpenTelemetry.
- `iron_platform_detect::alloc::CountingAllocator`: counts heap allocations in
  programs that declare it.
- `MainContext::set_light_from_motion` and `set_content_under_system_bars`
  change both while the app runs. `MaterialRamp` is in the prelude.
- Windows apps free their caches when the system runs out of memory.
- Effects the app writes: `EffectShader` (WGSL) and `Md3ShaderEffect`, which
  draws any content through one. Needs the wgpu renderer; with Direct3D 11 the
  content is drawn without the effect and the log says so.
- `Md3Particles`: bursts and streams (`ParticleStyle::confetti`, `snow` and
  your own) in two draw calls. None with reduced motion.
- `Md3VectorAnimation` plays vector animation files in JSON: shapes, strokes,
  gradients, trims, masks and precompositions. What a file uses outside of
  that is listed by `VectorAnimation::unsupported`.
- Dialogs and sheets can come out of the element that opened them, or fade in
  place: `with_entrance(PanelEntrance::From(shared_element))`.
- Bars that shrink as the content scrolls:
  `with_minimize_on_scroll(&scroll_state)` on `Md3NavigationBar` and
  `Md3FloatingToolbar`.
- `Md3Material::with_extended_backdrop`: the glass of a side bar goes on with
  the picture beside it, mirrored.
- `WinitApp::with_light_from_motion`: the light on the glass follows the tilt
  of the device (Android and iOS). Off by default.
- `with_scroll_edges` in `DesignConfig` and `ThemeOverride`, and
  `MainContext::set_scroll_edges`: every scrolling area blurs and fades its
  content at the edges, without asking one by one.
- Over the glass of the library's bars, menus and sheets, text and icons in
  the surface inks take their light from what is behind them.
- Components in perspective: `Md3FlipCard` turns over, `Md3HoverTilt` leans
  towards the pointer, and any widget can with `Widget::paint_projection` and
  `Tilt`. Touch, focus and assistive technology follow the picture.
- Mesh gradients: `MeshGradient` and the backdrop `Md3MeshGradient`, which
  glides from one to the next and can drift.
- `BoxStyle::glow`: light around a component.
- `GlassTuning::with_grain`: fine noise on the glass of the whole theme.
- Direct3D 11 draws in extended range on HDR displays, as wgpu does.
- Glass shapes that join as they come close (`Md3GlassGroup`), progressive
  blur (`MaterialStyle::ramp`) and scroll edges that blur
  (`ScrollEdgeEffect`).
- `Md3IconMotion`: nine effects for icons, among them one that draws its
  outline. Font axes can be animated from a signal.
- Screen transitions in `RouterView` (`ScreenTransition`): slide, fade, sheet
  and zoom from an element, all following the back gesture.
- `Md3PhaseMotion`, a sequence of poses; `Md3NumberMotion`, digits that roll;
  `Md3PullToRefresh`; outlines and gradients in `Md3Text`.
- Vibrant inks over glass (`ColorRole::VibrantPrimary` and the two others).
- The theme changes with a fade, the focus ring glides, and
  `with_glass_intensity` sets how strong the glass is, down to opaque.
- `WinitApp::with_window_material`: the window background shows the system
  material behind it (Windows 11, macOS). Solid where the system has none and
  with reduced transparency.
- `WinitApp::with_content_under_system_bars`: the app's content goes to the
  edges of the screen, blurred and faded under the system bars. Widgets keep
  clear of them with `env(safe-area-inset-*)`.

### Changed

- `window::HostInstant` names the clock `WinitApp::step_frame_with_now` takes:
  `std::time::Instant` on native systems. On the web it is no longer
  `iron_engine_ui::time::Instant`, which stops when automation freezes the
  clock.
- A container with `Overflow::Auto` (the default) clips only while its
  content does not fit. Shadows and glows at its edges used to be cut.
- `PlatformServices` has a new field, `motion`. Use
  `iron_platform::UnsupportedMotion` in a bundle of your own.
- `HitGeometry::matrix` is a `Projective2`, for components in
  perspective. `matrix.affine()` gives the `Affine2` of a flat one.

### Fixed

- Web: an app whose clock was frozen by automation (MCP `clock`) stopped
  drawing, and `clock advance` never answered. Frames are now paced by real
  time on the web too, as on the other systems.
- `iron test --web` no longer opens Chrome with `--enable-unsafe-webgpu`,
  which made it show a security warning and was not needed.
- A memory warning now empties the text, font and decoded image caches. It
  only freed GPU scratch memory before.
- A font database created where an older one had been could receive a font of
  the old one.
- A component that moved, grew or turned lost its shadow meanwhile, and could
  bring up the scrollbars of the container around it.
- While a dialog shrinks with the back gesture, touch and the focus ring
  follow it.
- A change of a system preference that arrived while a frame was being built
  could go unnoticed until the next one.
- `iron-gpu-d3d11` builds with its `wgpu` feature on its own.
- With Direct3D 12, a curve of thousands of short segments could show holes: two
  neighbors rounded the same distance differently and neither painted the pixel.
- On Android 11 or later the clock and icons of the system bars follow the
  theme: they were white over a light app.
- Straight corners of a box were drawn at three quarters of their strength.

## [0.4.0] - 2026-12-19

On Windows apps now draw with Direct3D 11 by default and take far less memory:
a resident app with two windows went from 66 to 16 MB of private memory and from
74 to 22 MB of video memory (at 100% scale). **Moving from 0.3:** see the bold items under
Changed, and Removed.

### Added

- `WinitApp::with_gpu_released_when_hidden`: an app that stays in the
  background (a tray app, a launcher) gives the whole GPU back five seconds
  after its last window is hidden, and opens it again when a window is shown
  or opened. A two-window app went from about 60 to 10 MB of private memory
  and to zero video memory while hidden; the first frame after showing takes
  about 0.4 s instead of 7 ms. Off by default.
- A second renderer on Windows, in Direct3D 11 (new crate `iron-gpu-d3d11`),
  with a small memory footprint. The host chooses by itself when it opens the
  device (see Changed); `WinitApp::with_graphics_api` fixes one, and the
  environment variable `IRON_GRAPHICS_API` (`d3d11` or `wgpu`) wins over the
  app. Only the chosen one is opened. A two-window app
  went from 66 to 24 MB of private memory. Not drawn with it: 3D, textures of
  a wgpu device, zero-copy video, partial repaint and extended range; charts
  are drawn on the CPU.
- `WinitApp::with_on_renderer_ready`: called once the windows can draw, with
  either renderer. `with_on_gpu_ready` needs a wgpu device, so it is never
  called with Direct3D 11, and `gpu_context` is `None`.
- A Windows app can leave wgpu out and draw with Direct3D 11 alone: the
  features `window-host` (the window host) and `wgpu` (the renderer), which
  `native-host` turns on together. A two-window app goes from 15.3 to 9.5 MB on
  disk. Without `wgpu` there is no 3D, no GPU code of the app's own, no
  zero-copy video and no extended range; every other system needs it.
- `WinitApp::with_gpu_binding_limit`, for an app that keeps tens of thousands
  of textures or materials alive (see below).
- `iron_engine_core::text::quads`: text draw commands turned into glyph quads
  (`GlyphRuns`, `GpuGlyphInstance`) with no GPU type, so any renderer queues
  text the same way. The wgpu text renderer uses it; its API is unchanged.
- `inspect_tree` tells the state of each node: `selected`, `checked`, `mixed`,
  `expanded`, `collapsed` and `invalid` in the text, plus `unselected` and
  `unchecked` in the JSON (`states`). `NodeView::states` has them in Rust, and
  the inspector's `diff` compares them and `offscreen`.

### Changed

- On Windows an app is drawn with Direct3D 11 unless it declares something only
  wgpu (Direct3D 12) does: `with_on_gpu_ready`, `with_on_gpu_frame`,
  `with_extended_dynamic_range(true)`, `with_zero_copy_video(true)` or
  `with_flat_damage(true)`. **An app that shows 3D (`Md3Scene3D`) or reads
  `gpu_context` without those must add
  `.with_graphics_api(GraphicsApi::Wgpu)`**; the log and the telemetry warn
  when that is missing. Other systems still use wgpu.
- On Windows the event loop no longer stops while the display takes a frame: a
  window whose turn has not come is put aside, and the loop waits for it
  together with the messages. During an animation the loop answers at once
  instead of after about 24 ms, hiding the windows takes 1 to 2 ms instead of
  up to 63, and one of two animated windows can no longer take most of the
  frames. With Direct3D 11 and 12.
- One change draws one frame: each window asked for itself again while it was
  being drawn, so ten separate changes drew thirty frames.
- The renderer is built with the graphics APIs each system draws with: on
  Windows OpenGL is gone (0.7 MB less in the executable, 0.5 MB less private
  memory, and `opengl32.dll` is no longer loaded), so `WGPU_BACKEND=gl` does
  nothing there. An app that uses `iron-host-winit` directly with
  `default-features = false` now turns on its `wgpu` feature; in
  `iron-engine-ui` the features `mcp`, `inspector` and `native-accessibility`
  no longer turn wgpu on by themselves, `native-host` (default) does.
- A change of text costs less: a short label that goes back and forth between
  two names is no longer shaped again each time, plain ASCII text takes a
  shorter path through the shaper, and looking a shaped text up takes half the
  time. About 5% less CPU in a two-window app whose labels keep changing.
- A smaller program: the code that reads the per-thread values is written
  once instead of once per type of value, and printing a table of UI texts
  for debugging (`UiStrings`) shows one field instead of all of them. The
  measured two-window app lost 215 KB (16.1 to 15.9 MB).
- **Vulkan on Windows is now the cargo feature `vulkan`, off by default**
  (`iron-engine-ui`, `iron-host-winit`, `iron-gpu-wgpu`, `iron-video`): the
  same app lost another 1.3 MB (15.9 to 14.6 MB). The host never chose Vulkan
  there by itself. Without the feature `WGPU_BACKEND=vulkan` is ignored with a
  warning, as is any backend the program was built without. Linux and Android
  always have Vulkan.
- With Direct3D 11 the device opens while the window is being made instead of
  after it: a two-window app is up in 201 ms instead of 225. Most of what is
  left is the graphics driver loading.
- A frame that shows what the window already shows is not drawn nor sent to
  the display: a row that changed out of view, an animation scrolled away, a
  value set to what it was. Scenes with effects are still drawn every time.
  `FrameCounters::unchanged` counts them, and `iron_engine_core::scene::digest`
  has the hash.
- `Md3List` draws only the rows in view. A list of hundreds of rows inside a
  scroll view made the text of all of them at each change. The screen reader
  still finds every row.
- The tables of interface texts are stored once in a program instead of once
  per crate that reads them: 1.4 MB less in every executable.
- With Direct3D 11 a two-window app uses 16 MB of private memory instead of 25,
  and a quarter less CPU while it animates: the driver no longer keeps threads
  of its own, only the rows in use of the glyph atlas go to the card, and the
  shaders of images, vectors and effects are made when first drawn.
- The embedded fonts are read from the program instead of copied, and the
  system's fonts are listed only when some text needs a character the embedded
  font lacks. `ShapedFont::data` returns the new `FontBytes` (it dereferences
  to the bytes) instead of `&Arc<[u8]>`.
- The first emoji and the first Chinese character of an app take 0.2 MB and
  1 ms instead of 40 MB and 26 ms: only the font that draws the character is
  opened (every font tried before it was copied to memory), and on Windows the
  system's own fonts are mapped. `text::install_font_file_reader` lets a host
  do the same for its fonts.
- On Windows the device reserves room for 65,536 bindings instead of one
  million: 28.6 MB less video memory in every app (a two-window app went from
  74 to 45 MB).
- On Windows the adapters are listed once when the app opens, not twice: about
  0.15 s less until the GPU is ready.
- On Windows the two pipelines every frame needs compile at the same time, and
  the primitive shader no longer repeats its costliest call: they are ready in
  about 137 ms instead of 168, and the first frame comes about 25 ms sooner.
- Instance buffers that grew for one large frame shrink again once the app is
  at rest with a small scene, instead of keeping the peak size until it
  closes.
- A window hidden for 5 seconds (a tray app, a launcher) gives back its
  swapchain; the video memory of a two-window app went from 134 to 75 MB. It
  is created again when the window is shown, which may show the theme's
  background for one frame. A minimized window keeps it, for the taskbar
  preview.
- A theme change that leaves the style alone (light to dark, text size, color)
  keeps the resolved style tables instead of building them again: switching
  light and dark takes about 0.4 µs, down from 4.6 µs.
- Less CPU while an app animates, most of it with Direct3D 12 and Vulkan: the
  window's thread no longer waits for the GPU while it presents (the thread
  that follows the frames held a lock of wgpu that presenting needs), a
  finished frame wakes the app only when something reads its result, a change
  that comes before the display takes another frame no longer costs a paint
  message, base shapes and text share one render pass, and a paint message
  with nothing to repaint is not handed to the system.
- A light frame is drawn whole straight into the window instead of in part and
  then copied (`FlatDamage::with_light_frames_direct`, on in the host;
  `FlatWholeReason::Light` in the telemetry). Such a window keeps no
  persistent frame.
- The host keeps everything it knows about the graphics API behind one
  internal boundary, and the main and the secondary windows draw through the
  same steps. Nothing changes on screen.

### Removed

- The public fields `surface` and `config` and the method `render_frame` of
  `SecondaryNativeWindow`: they exposed the graphics API of the host. The
  host draws the window; `WinitApp::request_secondary_capture` reads what it
  shows.

### Fixed

- A window opened after the first one takes the color format of the app's
  pipelines. With extended dynamic range it took its own, which the pipelines
  were not made for. Its first size is also kept within what the device can
  make.
- Strokes made of many short segments (sampled curves, chart lines) no longer
  show a lighter dot at every vertex, on the CPU canvas and on the GPU. The cut
  between two segments was smoothed as if it were an edge of the line. On the
  GPU, translucent strokes with round joins no longer show darker dots either.
- `request_exit` ends the app when its windows are hidden or minimized. The
  event loop went back to waiting for a message after the request, and the
  system sends none to a hidden window, so a tray app stayed alive after
  asking to leave.
- `iron test`: a step with `expect_effect` that only selects, checks or expands
  something no longer fails with "the screen did not change". After a script that
  fails, `--launch` opens a new app for the next one, so one failure does not take
  down the rest.

## [0.3.1] - 2026-12-17

### Fixed

- Android: the app no longer aborts with "out of TLS keys". Each
  `thread_local!` static held its own `pthread` key, and bionic allows 128 per
  process, shared with the system and every library; the library had about
  180. The new crate `iron-thread-store` keeps every per-thread value of the
  library behind one key (`thread_store!`, same input as `thread_local!`), and
  `tests/thread_store_only.rs` fails on a new `thread_local!` in a library
  crate.
- `iron-engine-winit` 0.30.14 is published: the 0.3.0 crates use
  `WindowEvent::HoveredFileMoved`, which 0.30.13 lacks, so `iron-host-winit`
  0.3.0 did not build from crates.io. A new resolve picks 0.30.14; a project
  whose lockfile holds 0.30.13 runs `cargo update -p iron-engine-winit`. A
  release guard now fails when the winit copy changes without a new version.
- Docs: `FileWorkspaceStorage::for_app` says it needs a data directory in the
  environment (desktop and iOS); `KeyValueWorkspaceStorage::for_app` works on
  every platform, Android and the web included. The gallery and its docking
  sample use it.
- Docs: 12 broken intra-doc links fixed; `cargo doc --workspace` builds
  without warnings.

## [0.3.0] - 2026-12-17

This release breaks the public API in several places (see **Changed** and
**Removed**): every public error enum is now `#[non_exhaustive]` (add a `_`
arm to exhaustive matches), the scene renderer error is `SceneRenderError`,
`DragEnd` and `DragSnapshot::source` changed with the single drag mechanism,
and several builders share one name (`with_on_change`, `with_selected`).

### Added

- Gallery: a "Date limits and calendars" page (earliest and latest dates,
  weekends unavailable, time limits with a 15-minute step, a range that cannot
  span a blocked day, and a playground with the twelve calendar systems), and
  sections for the switch thumb icons and `with_on_change`, slider tick marks
  and value label, button sizes, validation by a function and an asynchronous
  check, a persistent rich tooltip with actions, the press effects in a
  `ThemeScope` (with a custom painter), the code editor tab size, initial focus
  in a dialog, and filter, cell editing and CSV export on the treegrid. Six
  new test scripts cover validation, date limits, the treegrid filter, the
  tooltip actions, the multiple-choice `Md3Select` with its filter, and
  dragging a docking tab into another group.
- Date limits on every date component (`Md3DatePicker`,
  `Md3DateRangePicker`, `Md3DateWheel`, `Md3DateField`, `Md3DateRangeField`),
  from one builder macro: `with_min_date`, `with_max_date`,
  `with_date_unavailable(Fn(CalendarDate) -> bool)`, `with_date_limits` /
  `set_date_limits(DateLimits)`, `date_limits`, `min_date`, `max_date`.
  A day that cannot be chosen paints the disabled state of its `DateCell`
  slot cell, is reported disabled to accessibility and is not selectable; the
  keyboard skips to the next available day; the month arrows (disabled at
  the ends), the year grid and the month grid stop at the limits; the wheel
  lists only allowed years, months and days. A typed date outside them gives
  the reason in the field's owner error slot (`DateLimitError`, new
  `UiStrings` keys `date_before_min`, `date_after_max`, `date_unavailable` in
  the six locales). A range cannot cross an unavailable day unless
  `with_allow_unavailable_in_range(true)`.
- Time limits on `Md3TimePicker` and `Md3TimeWheel`: `with_min_time`,
  `with_max_time`, `with_minute_step`, `with_time_limits(TimeLimits)`, with
  one clamping rule shared by the dial and the wheel.
- `Md3DatePicker::with_mode_toggle(true)`: the MD3 pencil button switches
  between picking and typing the date (`DatePickerMode`, `set_mode`,
  `typed_text`, `typed_error`, `TypedDateError`; `UiStrings`
  `date_input_mode`, `date_calendar_mode`).
- Calendar systems (`md3_design::motion::calendars`, trait `CalendarSystem`,
  `CalendarKind`): Gregorian, Japanese, Buddhist, ROC, Islamic civil, Islamic
  tabular, Umm al-Qura (official table for 1300-1600 AH, civil arithmetic
  outside), Persian, Hebrew, Indian, Coptic and Ethiopian. `with_calendar`
  on the five date components; the value stays a Gregorian `CalendarDate`.
  The month grid follows the system (13 months in a Hebrew leap year), and so
  do the month and year steps. `CalendarLocale` gains `language`,
  `calendar`, month and era names per system and language (English
  transliteration as fallback), `weekday_abbreviations`, `with_calendar`,
  `set_calendar`, `month_name_in`, `era_name`. `DateFormat` gains the `G`
  (era) and `E`-`EEEE` (weekday) tokens and formats and reads in the
  locale's system.
- `CalendarDate::add_months` and `add_years` (day clamped to the target
  month). `with_year_range`, `with_first_weekday` and `with_calendar` on the
  date fields, which pass them, and today's date, to their pickers;
  `with_year_range` and `with_calendar` on `Md3DateRangePicker` and
  `Md3DateWheel`.

- Swappable press effect: `PressEffect { Ripple, Highlight, None,
  Custom(PressEffectId) }` in `RippleStyle::effect` / `RipplePatch::effect`
  (`with_effect`, `effect`), so it is set in the theme, a `ThemeScope` or
  per instance. `Highlight` is a flat overlay that fades in while pressed
  and out after the release; `None` draws nothing for the press (hover and
  focus layers unchanged). Custom painters are registered with
  `register_press_effect` (a free function: painters belong to the UI
  thread, not to a theme; in `prelude::gpu` with `press_effect_painter`,
  `PressEffectFrame` and `PressEffectPainter`); an id with no painter
  paints the wave. Reduced motion keeps the wave off; a
  highlight or custom effect shows with no animation (`progress` already
  adjusted). The effect in force is reported in the CSS variable
  `--iron-sys-press-effect`.
- `Md3Switch::with_on_change(Fn(bool))` and
  `Md3Checkbox::with_on_change(Fn(CheckState))`: called once per user toggle
  (pointer, keyboard, accessibility action) after the state and a bound
  signal are written; never on `set_*`, `toggle` or a bound signal change.
- `ButtonSize { ExtraSmall, Small, Medium, Large, ExtraLarge }` for
  `Md3Button` (`with_size`, `set_size`, `size`, `ButtonSize::metrics`):
  height, icon, padding, label type and pressed corner from the M3
  Expressive tokens, one height scale shared with `IconButtonSize`
  (`widget_kit::size_scale`). The default `Small` paints as before. The
  button's corners morph to the size's pressed shape while pressed and its
  focus ring follows the painted corners.
- `with_autofocus(bool)` on `Md3Button`, `Md3IconButton`, `Md3Fab`,
  `Md3Switch`, `Md3Checkbox`, `Md3Chip`, `Md3ToggleButton`, `Md3RadioButton`,
  `Md3TextField`, `Md3Select`, `Md3Slider` and `Md3RangeSlider` (its first
  thumb) (`widget_kit::autofocus`, `Widget::autofocus_target`): the
  first layout after mount requests the focus once; `Md3Modal` gives a marked
  descendant the initial focus over `InitialFocus` on every open.
- `Md3Switch::with_thumb_icon` / `with_thumb_icon_unselected`: a 16 dp icon
  in a 24 dp thumb (both states), coloured from the state.

- Field validators: `with_validator(Fn(&str) -> Option<String>)` and
  `with_async_validator(delay_ms, Fn(String, ValidationResponder))` (with
  `add_validator`, `set_async_validator`, `is_validating`) on the text,
  number, password and autocomplete fields, the text area, the OTP field and
  the chips field. They run on blur, on submit and after each edit once
  validated, after the built-in rules, into the field's own-validation slot;
  the asynchronous one is debounced after edits, drops stale answers, shows
  the kit spinner and reports busy, and holds a submit until it answers. One
  runner: `widget_kit::field_validation::FieldValidation`.
- `FocusRing::outside` and `FOCUS_GAP_DP`: a focus ring drawn outside the
  painted shape, 2 dp away, with concentric corners.
- Style by interaction state. A `StatePatch` (fill, content color, border,
  elevation, corners, state-layer color and opacity) can be set for
  `StateKind::{Hovered, Focused, Pressed, Dragged, Disabled, Selected, Error}`
  on the theme (`set_group_state`, `set_slot_state`, `DesignConfig` and
  `ThemeOverride` equivalents) and on an instance
  (`StyleOverride::hovered(..)` and siblings). Components fade between state
  styles and follow reduced motion; high contrast drops the state colors. A
  component with no state patch paints what it painted before.
- Style slots for the items of composite components, read for their state
  patches: `MenuItem`, `Tab`, `NavigationItem`, `ToolbarItem`, `Slider`,
  `Rating`, `StepperStep`, `DataRow`, `PageButton`, `DateCell`, `SearchBar`,
  `Breadcrumb`, `CodeEditor`.
- Slider parts: `StyleSlot::SliderTrack` (inactive track) and
  `StyleSlot::SliderTick` (tick marks and stop indicators), with their own
  state patches and fades on `Md3Slider` and `Md3RangeSlider`; default and
  disabled colors unchanged. Slider sizes in `ComponentMetrics::slider`
  (`SliderMetrics`: track height, handle width at rest and pressed, handle
  height). `with_ticks(SliderTicks::{Auto, Hidden, Always})` and
  `with_value_label(SliderValueLabel::{WhileDragging, Always, OnFocus,
  Never})` on both sliders.
- `Md3RangeSlider`: error and required (`with_error`, `with_required` and
  siblings; style state and accessibility only), the interaction events
  (`with_on_hover`, `with_on_focus_change`, `with_on_press_change`,
  `with_on_long_press`, `with_on_double_click`, signals),
  `with_accessible_description`.
- `with_style` on components that had no per-instance style: toggle button,
  radio, rating, sliders, segmented button, button group, split button,
  stepper, tabs, navigation bar, rail and drawer, breadcrumb, toolbar, FAB
  menu, search bar, list, autocomplete, OTP field, date pickers, snackbar,
  toast host, sheets, tooltip, modal, internal window, code editor; and
  `with_item_style` for the repeated parts of the data grid, tree grid, tree
  view, virtual list and grid, paginator, dock tab group, title bar, floating
  toolbar and FAB menu (`with_card_style` for data grid cards,
  `with_field_style` on date, time, range and color fields).
- `PopupContent` hooks for state styles (`sync_state_style`,
  `tick_state_style`, `state_style_idle`,
  `set_state_style_reduced_motion`), driven by `PopupHost`.
- Widget kit: `StateFade`, `ItemFade`, `StateMix`, `OwnLook`,
  `ThemeManager::restyled_slots` and `styled_state_slots`,
  `CssContext::styled_states`, `Md3TextField::sync_state_style`.

- Colors of single roles. `DesignConfig::with_color(role, color)`,
  `ThemeManager::set_color(role, Option<Argb>)` / `pinned_color(role)` /
  `set_colors` / `colors()`, `ThemeOverride::with_color` / `with_colors` (a
  `ThemeScope` changes a role for its subtree) / `without_color` (it gives
  an inherited pin back to the generated scheme) and `MainContext::set_color`
  pin a `ColorRole` to an exact color without changing the seed
  (`ColorOverrides`). The content role of a pinned fill stays readable unless
  it is pinned too; high contrast and forced colors ignore the pins, and a
  pin changed meanwhile keeps the revision.
  `ColorRole::ALL` and `ColorRole::is_scheme_field`.
- Application tokens. `TokenValue::{Color, Role, Number}` registered under a
  name: `DesignConfig::with_token`,
  `ThemeManager::set_token(name, Option<TokenValue>)` (`None` removes) /
  `set_tokens` / `token` / `token_color` / `token_number` / `token_fill` /
  `app_tokens`, `ThemeOverride::with_token` / `with_tokens` /
  `without_token` (it removes an inherited token),
  `MainContext::set_token(name, Option<TokenValue>)`
  (`AppTokens`). A token that references a role follows dark mode. Exported
  as the CSS variables `--app-<name>`.
- Motion tokens. `DurationToken` (`Short1`..`ExtraLong4`) and `EasingToken`
  with the Material 3 values, a duration scale and springs tuned per
  `SpringPreset`, held in `MotionSpec`: `DesignConfig::with_duration` /
  `with_easing` / `with_spring` / `with_duration_scale` / `with_motion_spec`,
  `ThemeManager::duration` / `easing` / `spring` / `duration_scale` /
  `motion` / `motion_spec` and their setters, `ThemeOverride::with_duration`
  / `with_easing` / `with_spring` / `with_duration_scale` /
  `with_motion_scheme` / `with_motion_spec`, `MainContext::set_motion_spec`.
  The fade of reduced motion has the same three entries:
  `DesignConfig::with_reduced_fade`, `ThemeManager::reduced_fade` /
  `set_reduced_fade`, `ThemeOverride::with_reduced_fade`. A theme stores its
  spec normalized (`MotionSpec::normalized`): an entry set to its Material 3
  value is an entry not set, so it keeps the revision.
  `MotionTokens::duration`, `easing`, `ease`, `duration_scale`,
  `reduced_fade`, `solver`, `spring_ease`. CSS variables
  `--md-sys-motion-duration-*`, `--md-sys-motion-easing-*` and
  `--iron-sys-motion-duration-scale`.
- `CssContext::motion` (`with_motion`): the motion of the theme in force,
  filled by `render_widget_tree` and by `ThemeScope`.
  `SpringTrack::set_motion` / `with_motion` / `set_spring` / `spring` /
  `preset` and `InteractiveTransition::set_motion` / `with_motion` /
  `set_spring` / `spring` / `reduced_fade` take the springs and the
  reduced-motion fade of the theme; a spring in flight keeps its position and
  velocity.
- `SpringSolver::with_params` and `set_params`, `Ease::spring_with`,
  `SpringPreset::ALL`.
- Interaction events on every interactive component, from one
  implementation: `with_on_hover`, `with_on_focus_change`,
  `with_on_press_change` (`Fn(bool)`), `with_on_long_press`,
  `with_on_double_click` (`Fn()`) and `with_interaction_signals` on
  `Md3Button`, `Md3IconButton`, `Md3Fab`, `Md3Chip`, `Md3Switch`,
  `Md3Checkbox`, `Md3RadioButton`, `Md3ToggleButton`, `Md3Slider`,
  `Md3Rating` and `Md3SelectableTile`; hover, focus and signals on
  `Md3TextField` and `Md3Select`. The release of a long press is not a
  click. A component with none of them set pays one pointer and no frame.
- Press-and-hold repeat: `with_repeat(true)` on `Md3Button`,
  `Md3IconButton` and `Md3Fab` runs the click again after 400 ms and then
  every 60 ms while held, and on the system's repeat of a held Enter or
  Space.
- `InteractionSignals { hovered, pressed, focused }`: the interaction state
  of a component as signals, to bind labels, colors or props to it.
- `Md3Interaction`: a wrapper that reports the hover, focus and press of its
  whole subtree with the same builders, plus `with_on_click`,
  `with_focusable` and `with_disabled`; `Md3Interaction::build` builds its
  content from the interaction signals.
- Widget kit: `interaction_events` (`InteractionEvents`,
  `InteractionSnapshot`, `HoldTimer`, `HoldPoll`, `HoldTiming`), the macros
  `interaction_event_builders!` and `interactive_leaf!`,
  `StateLayer::snapshot`, `InteractionFlags::snapshot` and `track`.
- Text input traits. `core::text_input::TextInputTraits` (`KeyboardKind`,
  `AutofillHint`, `EnterAction`, `Capitalization`, autocorrect, multiline,
  secret) says what a text widget expects of the system keyboard;
  `Widget::text_input_traits` reports it (forwarded by `delegate_widget!`)
  and `ImeState::traits` carries it to the host, with
  `host_bridge::text_input_traits_of` falling back to the accessible
  node's password flag. The web host sets `type`, `inputmode`,
  `autocomplete`, `enterkeyhint`, `autocapitalize`, `autocorrect` and
  `spellcheck` on its hidden input; the window host tells the input method
  when a field is secret and hands the rest to the platform through
  `NativeWindowQueries::set_text_input_hints` (`TextInputHints`,
  implemented on iOS as `UITextInputTraits`).
- Feedback (haptics and interface sounds).
  `core::feedback::request_feedback(FeedbackKind)` posts a request from any
  component; the window host hands it once per frame to the platform's new
  `Feedback` service (`PlatformServices::feedback`): haptics on Android and
  iOS, vibration in the browser, the system alert sound for warnings and
  errors on Windows and macOS. `FeedbackSettings` (`WinitApp::with_feedback`,
  `set_feedback_settings`) turns haptics and sounds on or off; sounds are
  off by default. `MockPlatform` records the calls; telemetry records the
  kind (`InputKind::Feedback`).
- Text input traits on every text widget: `with_keyboard`, `with_autofill`,
  `with_enter_action`, `with_capitalization` and `with_autocorrect` (from
  `text_input_builders!` and `TextInputOverrides` in
  `widget_kit::text_input`) on the text field, number field, password field,
  autocomplete, text area, OTP field, chips field, search bar, date, time,
  range and color fields, code editor and document editor. Each derives its
  traits from its configuration (password and sensitive fields are secret,
  e-mail validation asks for the e-mail keyboard, a numeric filter for a
  number pad, a search bar for the search keyboard, an OTP field for the
  one-time code) and the builders override one field at a time.
- Components ask for feedback by themselves, from one mapping in
  `widget_kit::feedback`: `Tap` for commands, `Toggle` for switches,
  checkboxes, radios and toggle buttons, `Selection` for options, tabs,
  segments, steps, ratings, sliders and wheels, `Limit` at the end of a
  range or a full field, `Error` when a field turns invalid on blur or
  submit, `LongPress`, and `Success`, `Warning` or `Error` for
  notifications. Changes from code, disabled and loading components ask for
  nothing.
- Hover, focus and interaction signals on `Md3NumberField`,
  `Md3PasswordField`, `Md3Autocomplete`, `Md3TextArea`, `Md3OtpField` and the
  date, time, range and color fields.
- `Md3Interaction::with_label`; a focusable or labelled `Md3Interaction` is
  an accessibility node of its own (a button when it has a click callback).
- `Md3OtpField` reports its caret box (`ime_caret_area`), so the system
  keyboard opens for it and follows the focused cell.
- MCP tools `read_text_input` (what the focused text field hands to the
  system keyboard, never its text) and `read_feedback` (the feedback the app
  asked for and what became of it); `McpHost::text_input_state` and
  `feedback_report`.
- Field status: error, required and supporting text with the same names
  and the same look on every input. `with_error` (a message, a `Signal` or a
  `Computed`), `set_error`, `error`, `is_invalid`, `with_required`,
  `set_required`, `is_required`, `with_supporting_text`,
  `set_supporting_text` and `supporting_text` on `Md3TextField`,
  `Md3NumberField`, `Md3PasswordField`, `Md3Autocomplete`, `Md3TextArea`,
  `Md3Select`, `Md3DateField`, `Md3TimeField`, `Md3DateRangeField`,
  `Md3ColorField`, `Md3OtpField`, `Md3ChipsField` and `Md3RadioGroup`;
  error and required (no line under them) on `Md3Checkbox`, `Md3Switch`,
  `Md3SegmentedButton` and `Md3Slider`. Each one paints the error color,
  sets the `error` style state and reports invalid, required and the message
  to assistive technology. The kit has the one implementation:
  `widget_kit::field_status` (`FieldStatus`, `field_status_builders!`,
  `paint_support_line`, `support_row_height`).
- A required field shows `*` after its label; the text field, the text
  area, the OTP field and the chips field check that they are filled in when
  the focus leaves and on submit (`UiStrings::field_required`).
- Loading on action controls: `with_loading`, `set_loading` and `is_loading`
  on `Md3Button`, `Md3IconButton`, `Md3Fab`, `Md3ToggleButton` and
  `Md3SplitButton`. A loading control blocks activation, keeps the focus, is
  not painted as disabled, shows a spinner in place of its icon and reports
  `busy`. The kit has the one implementation: `widget_kit::loading`
  (`Loading`, `loading_builders!`, `paint_spinner`).
- `Md3TextField::validation_error`, `set_validation_error`, `shown_label`,
  `check_required`, `sync_status` and `set_status_wake`, for components that
  show their status through a text field.
- `UiStrings::field_invalid_email`, in the six languages.
- `LabelIcons::with_spinner_room`, `leading_rect` and `paint_beside_spinner`.
- Drag and drop with typed data, between components and between windows.
  `core::drag_drop` holds one session per UI thread: `DragData` (any value,
  read with `get::<T>()`), `DragEffect` / `DragEffects`, `DragStart`,
  `DragPreview`, `start_drag`, `start_keyboard_drag`, `accept_drag`,
  `drag_session()` (signals), `drag_snapshot()`, `drag_threshold_dp()`. The
  interaction manager routes it with the new events `DragOver`, `DragEnter`,
  `DragLeave`, `Drop` and `DragEnd`; Escape, a cancelled pointer
  and a window losing focus cancel. `Md3DragSource` and `Md3DropTarget`
  (`iron_controls::drag_drop`, in the prelude with `DropInfo`) wrap any
  content; a target also takes the files of the operating system as
  `FileDropBatch`. Keyboard: Space or Enter picks up, Tab and the arrows
  choose a target, Enter drops, Escape cancels, each step announced
  (`UiStrings::drag_*`, in the six languages). On platforms with the native
  panel drag the session continues over the other windows of the app. The
  MCP tool `drag` reports the session it ran.
- `tree_view::TreeNodeDrag` and `data_grid::GridRowDrag`: the payloads of a
  tree node and of a data grid row, which any `Md3DropTarget` can take.

- Interaction effects in the theme: `InteractionEffects { state_layer,
  ripple }` with `RippleStyle` (on/off, color, opacity, expand and fade
  times). Set with `DesignConfig::with_interaction_effects` / `with_ripple` /
  `with_state_layer`, live with `ThemeManager::set_interaction_effects` /
  `set_ripple` / `set_state_layer`, per subtree with
  `ThemeOverride::with_state_layer` / `with_ripple` / `without_ripple`, from
  a job with `MainContext::set_interaction_effects` and
  per instance with `StyleOverride::ripple(RipplePatch)` /
  `without_ripple()`. `CssContext::effects` carries them; new CSS variables
  `--iron-sys-state-layer` and `--iron-sys-ripple*`. Under high contrast and
  forced colors the ripple in force (`ThemeManager::ripple`,
  `tokens().effects`, `--iron-sys-ripple-color`) has no color of its own:
  it is the content color that is painted.
- The press ripple on icon button, FAB, toggle button, chip, switch,
  checkbox, accordion header, list rows and each button of a segmented
  button, a button group and a split button, through one kit type
  (`widget_kit::ripple::{Ripple, ItemRipple}`). With the ripple off a control
  asks for no frame and adds no primitive.
- `GpuPrimitiveInstance::with_ripple` / `set_ripple` / `ripple_tinted`: a
  ripple in a color of its own, carried by a flag of the paint code and the
  state color (the instance stays at 160 bytes).
- `StateLayerOpacity::interaction_dragged` (drag over press, focus and hover)
  and `without_interaction`; `widget_kit::state_layer::activated_opacity`.
- `ExpressiveSpring::set_motion`, `StateFade::set_motion`,
  `Loading::set_motion`, `MotionPlayer::set_motion` and
  `expressive_support::sync_spring`.
- `Md3Select` options: `SelectOption` (label, value, supporting line,
  leading icon, disabled) and `SelectItem::{Option, Section, Divider}`;
  strings still convert, and indices count the options only. `items()`,
  `selected_option()`, bound selection `with_selected(Prop<Option<usize>>)`
  (two-way), multiple selection (`with_multiple`, `with_selected_indices`,
  `selected_indices`, `set_selected_indices`; checkboxes, the list stays
  open, header "a, b" or "N selected"), a filter field (`with_filter`,
  `filter_query`; matches marked, "no results" row), type-ahead without the
  filter, disabled options skipped by the keyboard, and only the visible
  rows of a long list painted and hit tested. The open list is a `ListBox`
  (multiselectable) the combobox controls, with sections as `Group`s.
  New `UiStrings` keys `select_selected_template` and
  `select_filter_placeholder` in the six locales.

- Rich tooltip with actions: `TooltipContent::with_action(label, Fn())` adds
  up to two text buttons (`RICH_TOOLTIP_MAX_ACTIONS`, `Md3Button` text
  variant; `TooltipContent::Rich` gains `actions: Vec<TooltipAction>`). The
  tooltip is then drawn by an `Md3Popover` and is a non-modal `Dialog` named
  by its title, not a `Tooltip` role. Opening never moves the focus; Tab from
  the anchor enters the actions, Tab past the last one closes it and returns
  to the anchor, Escape closes it and returns the focus, and an action closes
  it before its callback runs. The pointer may cross from the anchor onto the
  tooltip. `Md3TooltipBox::with_persistent(bool)` (`set_persistent`,
  `is_persistent`) keeps a shown tooltip when the pointer leaves until an
  action, Escape, a press outside it or the anchor losing the focus;
  `Md3TooltipBox::action_ids`. `Md3Popover::with_focus_on_open(bool)` lets a
  popover that opens on its own leave the focus on the trigger.
- `Md3CodeEditor`: `with_on_change(Fn(&str))` (user edits only, never
  programmatic ones), `with_word_wrap(bool)` / `set_word_wrap` / `word_wrap`
  (soft wrap; Up/Down and the scroll go by visual rows, the gutter numbers
  only the first row of a line), `with_tab_size(u8)` / `set_tab_size` /
  `tab_size` (`DEFAULT_TAB_SIZE` 4, `MAX_TAB_SIZE` 16) and `indent(outdent)`.
  Tab pads to the next tab stop, Tab and Shift+Tab with a selection indent and
  outdent every selected line in one undo step. While editing the editor keeps
  Tab (`wants_tab`); Escape and then Tab leaves it, and a read-only editor
  never keeps Tab. `scroll_line_offset` counts visual rows when wrapping.
- Treegrid filter, cell editing and export, built on the data grid's own
  pieces (shared `grid_common` module, no copies):
  `Md3TreeGrid::set_filter` / `clear_filters` / `filter` / `filter_count_text`
  / `with_filter` take the data grid's `ColumnFilter`. A matching node shows
  with its ancestors expanded, without changing the user's own expansion,
  which comes back when the filters are cleared.
  `with_on_cell_edit(Fn(&[TreeCellEdit]))` uses the data grid's editor and
  keys (Enter or F2 opens, Enter commits, Escape cancels, Tab/Shift+Tab move)
  and writes through the new `TreeProvider::set_cell` / `is_editable`
  (implemented by `VecTreeProvider`). `export_csv`, `export_delimited`,
  `export_xlsx`, `export_sheet` and the `_to_file` dialogs write the rows as
  displayed, depth first, with the tree column indented by `EXPORT_INDENT`
  spaces per level. `Md3TreeGrid::is_expanded` now reports the shown state,
  which under a filter includes the ancestors it opens.
- Drag sessions: `accept_drag_with(target, effect, DropHint)` lets a target
  show where the payload would land; the session paints the area in the
  target's window under the preview. Sessions with no source widget, driven
  by the host: `start_host_drag`, `set_host_drag_data`, `end_host_drag`,
  `drag_hosted`, `drag_hint`; `DragPreview::Hidden`.
  `InteractionManager::window_deactivated` (a window that loses the focus or
  is hidden cancels its drag and lets its target go), `routes_drag`,
  `set_drag_outside` / `drag_outside`.
- `FileDropBatch::label`, `filtered`, `may_pass`, `drag_start`, `drag_data`;
  `DroppedFile::named` (a hovered file, without taking browser bytes).
- Docking: `DockPanelDrag` (the payload of a panel drag, with
  `calculate_candidate` and `landing`), `DockLanding`,
  `DockWorkspaceView::start_panel_drag`, `panel_drag`,
  `take_pending_dock_move`; `docking::host::PendingDockMove`,
  `take_pending_dock_move`, `apply_dock_move`, `take_dock_move_notice`.
- `WinitApp::inject_file_drag(FileDragStep, position)` and
  `WinitApp::flush_file_drop`, for page hosts and automation.
- Vendored winit: `WindowEvent::HoveredFileMoved(PhysicalPosition<f64>)`,
  where files hover over the window (Windows `IDropTarget::DragOver`, macOS
  `draggingUpdated:`, X11 `XdndPosition`).

- `widget_kit::callback::Callback<F>`: one comparable callback type for
  arguments by value, borrowed or unsized (`Callback<dyn Fn(&str)>`,
  `Callback<dyn Fn(&[usize])>`), kept private by every control and set only
  by its `with_on_*`.
- `with_autofocus` / `set_autofocus` / `has_autofocus` on `Md3NumberField`,
  `Md3PasswordField`, `Md3Autocomplete`, `Md3TextArea`, `Md3OtpField`,
  `Md3ChipsField`, `Md3DateField`, `Md3TimeField`, `Md3DateRangeField` and
  `Md3ColorField` (`autofocus!(builders delegate ..)` / `widget delegate`);
  `set_autofocus` on every control that takes the mark.
- `Widget::visit_focus_parts`: the focus parts a widget owns without being a
  child (the range slider's thumbs), so a modal's focus trap includes them.
- `Md3Slider` / `Md3RangeSlider`: `set_ticks` and `set_value_label`.
- Kit trait `widget_kit::field_validation::ValidatedField` (`status_mut`,
  `run_validation`, `validation`, `validation_spinner_area`) for components
  built on a text field.
- `AccessibleNode::virtual_parent` / `with_virtual_parent`: a widget nests its
  virtual nodes. `Md3Select` publishes ComboBox -> ListBox -> one Group per
  section -> options; `Md3Autocomplete` and `Md3SearchBar` nest their options
  in their list.
- `SelectIndexError { index, len }`; `Md3SegmentedButton::set_selected_indices`.
- Date components: one set of calendar settings everywhere
  (`calendar_view_builders!`): `with_` / `set_` and a getter for
  `year_range`, `calendar` and `first_weekday` (no week on the date wheel).
  The fields pass them, and their limits, to their picker.
- `Md3DateRangeField::set_allow_unavailable_in_range` /
  `allows_unavailable_in_range`; `Md3DateRangePicker::allows_unavailable_in_range`.
- `Md3TimeField` takes time limits (`with_min_time`, `with_max_time`,
  `with_minute_step`, `with_time_limits`, with getters); a typed time outside
  them is refused with the reason.
- `TimeLimits::with_min` / `with_max` / `with_minute_step` / `check` /
  `minutes_of_hour` / `hours`, `TimeLimitError` (`BeforeMin`, `AfterMax`,
  `OffStep`); strings `time_before_min`, `time_after_max`, `time_off_step`.
- Date, time, range and color fields take the app's validators
  (`with_validator`, `with_async_validator`) on their text; the field's own
  format and limit errors win.
- `Md3DatePicker::with_mode(DatePickerMode)`.
- `CalendarKind::same_month_in(year, month, target_year)`: the same month by
  name in another year, shared by `add_years`, the date wheel and the year
  grid.
- Re-exports: `ButtonSize`, `ButtonMetrics`, `ValidationResponder`,
  `SelectIndexError`, `TimeLimitError`, `TypedDateError` in `widgets`; the
  prelude adds those and `CalendarKind`, `DateLimits`, `DateLimitError`,
  `DatePickerMode`, `SelectItem`, `SelectOption`, `TimeLimits`,
  `TooltipAction`; `prelude::gpu` adds `PressEffect`, `PressEffectId`.

- Docking by keyboard (WCAG 2.5.7): "Move Panel" in the tab menu or
  Ctrl+Shift+M on a focused tab bar starts a keyboard drag of the panel on
  the shared session. Tab or the arrows cycle the places (the zones of each
  tab group, the workspace edges, a floating window, a new window when the
  host opens windows), each one announced; Enter drops, Escape cancels.
  `DockWorkspaceView::start_keyboard_move`, `TabAction::MoveWithKeyboard`,
  `docking_ui::tab_group::MOVE_PANEL_SHORTCUT`, and
  `DockPanelDrag::group_candidate` is public; 15 new `UiStrings` keys
  (`tab_menu_move`, `dock_place_*`, `panel_floated_template`,
  `panel_torn_off_template`).

- `drag_drop::host_drag_stale`, `renew_host_drag`, `DragSnapshot::stale`;
  `InteractionManager::set_window_bounds` / `window_bounds`;
  `WinitApp::end_stale_host_drag`.
- `FileDropTarget` and `Md3FileDropZone`: `with_on_hover(Fn(bool))`; the zone
  gains `with_file_extensions`.

- `core::interaction::watch_outside_press(owner, area)`: a non-modal surface
  registers, on every paint walk, the area outside which it wants to hear a
  press; it receives `DomEventKind::PointerDownOutside { x, y, button }`
  before the press is dispatched and cannot consume it.
  `outside_press_watches(root)` lists them.

- `SegmentedButtonError { segments }` (Display, Error), exported with
  `SelectIndexError`; `Md3Popover::into_anchor` gives back the trigger.
- `iron_engine_core::core::keyboard::visit_focus_members` (the one walk a
  focus trap uses) and `unknown_focus_parts(owner, pushed)`; debug builds
  check every frame that each focusable hit box is a widget or a declared
  focus part, so a missing `visit_focus_parts` fails the widget's tests.

### Changed

- One drag mechanism. Dock tabs and files of the operating system are drag
  sessions of the core, like any other payload:
  - `DragEnd` is `{ dropped, position, outside, cancelled }`: where the
    pointer was released (source window logical pixels), whether that was
    over no window of the app, and whether the drag was cancelled.
  - `DragSnapshot::source` is an `Option<WidgetId>` (`None` for a session
    the host drives); it also carries `hint` and `hosted`.
  - A dragged dock tab starts a session with a `DockPanelDrag` payload at
    `drag_threshold_dp()` (was a fixed 4 dp). Each workspace answers with
    the zone under the pointer as a `DropHint`, in its window or another;
    the drop docks there, across windows too. A release over no target
    floats the panel, or tears it off into a window of its own when it is
    outside the workspace or every window. The handle of a panel window
    publishes a session the host drives, answered by the same workspaces.
    The session paints the zone and the chip; the workspace paints no drag
    overlay of its own.
  - Files hovering over a window are a session with a `FileDropBatch`
    payload (named where the platform names them), routed at the point the
    system reports, with one `Drop` carrying every file of the gesture.
    `Md3DropTarget`, `FileDropTarget` and `Md3FileDropZone` take them through
    `DragOver`/`DragEnter`/`DragLeave`/`Drop`.
    `FileDropTarget` takes every batch and still reports the refused files;
    its highlight goes at the next tick when the session ends without a
    `DragLeave`. A host that finds the files' session already open on its
    thread joins it, and opens a new one when its own was ended elsewhere.
  - The web host follows `dragover` with the files' session.
- `CalendarLocale::month_names` is a `Vec<String>` (the months of its
  calendar system, 13 for some) instead of `[String; 12]`.
- `Md3DateRangePicker` shows the days of the neighbouring months (dimmed)
  and lets them be chosen, as `Md3DatePicker` does, and reads its days to
  accessibility with the long date instead of the short one.
- The XLSX date serials and the chat's day labels use `CalendarDate`
  arithmetic instead of their own copies of the civil-date formula (same
  values).

- `Ripple::paint`, `paint_centered`, `overlay`, `ItemRipple::paint`,
  `overlay`, `StateLayer::styled_instance`, `styled_circle` and
  `paint_ripple` return `PressPaint` (push it with `out.extend(..)`)
  instead of `Option<GpuPrimitiveInstance>`, so a custom press painter can
  add primitives.
- `Md3MotionView` (ripple kind) presses through the kit `Ripple`: it follows
  the theme's ripple and press effect, and paints the wave in the primary
  color over its `primary_container` surface (it used to cover the surface
  with the primary color and draw an untinted wave).
- `Md3Select::with_on_change` takes `Fn(&[usize])` (the selected indices,
  as `Md3List`, `Md3SegmentedButton` and `Md3ButtonGroup`) instead of
  `Fn(usize)`, and the public field `on_change` is private;
  `options()` returns `&[SelectOption]` instead of `&[String]`;
  `set_options`/`with_options` take any `Into<SelectItem>`. The pending
  index of `set_selected_index` is now the selection itself: an index with
  no option yet reads as no selection until the options arrive.
- One callback name for a value change: `Md3Chip::with_on_selected_change`,
  `Md3ToggleButton::with_on_toggle` and `Md3IconButton::with_on_toggle` are
  removed, `with_on_change` stays (the public fields `on_selected_change` and
  `on_toggle` are now `on_change`). `Md3Chip::with_selected` and
  `Md3ToggleButton::with_selected` take `impl Into<Prop<bool>>`, two-way with
  a writable signal.
- `Md3RangeSlider::name` and `disabled` are private: `name()`, `set_name`,
  `is_disabled()`, `set_disabled` (`with_disabled` still takes a fixed or
  reactive value). The constants `SLIDER_TRACK_HEIGHT`,
  `SLIDER_HANDLE_WIDTH`, `SLIDER_HANDLE_PRESSED_WIDTH` and
  `SLIDER_HANDLE_HEIGHT` are gone: the sizes are
  `ComponentMetrics::slider` (`Md3Slider::geometry()`,
  `Md3RangeSlider::geometry()`).
- Submitting a text area (Ctrl+Enter, or Enter with `EnterKey::Submit`) now
  runs its required check, as its blur does.
- The built-in components read the motion tokens of the theme: every spring
  takes the spring of its preset from `ctx.motion` in `layout`, so
  `with_spring`, the motion scheme and a `ThemeScope` reach them; the state
  layer and the change between state styles take the fast-effects spring and
  the reduced-motion fade of the theme; the loading spinner follows the
  duration scale; the glow of a glass surface fades in `DurationToken::Long1`.
  With the default theme the timings are the same.
- The button's press ripple is drawn in the content color at the theme's
  ripple opacity (12 % at the press point) instead of white at 2.4 %.
- Hover, focus and open layers that had fixed opacities now follow the
  theme's `StateLayerOpacity`: rows and cells of the data grid, tree grid,
  virtual list and grid, data grid cards, page buttons, the focused toast,
  menu bar and mega menu titles, the tiered menu trigger, status bar buttons
  (press and focus are now separate levels) and the drop highlight of the
  tree view (`drag`).
- `ThemeManager::state_layers()` answers the opacities in effect (zero for
  hover, focus, press and drag with the state layer off);
  `config().state_layers` keeps the configured ones.
- `StateLayer::styled_instance` and `styled_circle` take the theme and
  include the press ripple; `RippleState` has public `peak_opacity`,
  `expand_seconds` and `fade_seconds`, and `start_press_with` takes a
  `RippleStyle`.
- `StyleOverride` has a new public field, `ripple`.
- `MotionTokens` no longer implements `Eq` (it holds the motion tokens, which
  are floats) and has a new public field, `spec`; `MotionTokens::spring`
  answers the spring the theme tuned before the one of the scheme.
- New public fields: `DesignConfig::colors`, `tokens` and `motion_spec`;
  `ThemeOverride::colors`, `tokens`, `motion_scheme` and `motion`;
  `DesignTokens::app`; `CssContext::motion`.
- `CssVarRegistry::sync_design_tokens` removes the `--app-*` variables the
  tokens no longer have.
- Text fields, selects, the range slider, the OTP field, date pickers and the
  tree view now track the pointer hover (read only by state styles).
- `StyleOverride` has a new public field, `states`; `CssContext` has a new
  public field, `styled_states`; `StyleSlot` has new variants.
- `ImeState::password` is replaced by `ImeState::traits`; read
  `ImeState::is_secret()`. `PlatformServices` has a new public field,
  `feedback`.
- `Md3TextField::set_error_text` is now `set_error`, and `error_text()` is
  `error()`; `Md3TextArea::error_text()` is `error()`; `Md3ColorField::error_text()`
  is `error()`.
- `with_required` takes `impl Into<Prop<bool>>` and `with_supporting_text`
  takes `impl Into<Prop<String>>` (a `&str`, a `String` or a signal) on
  every input (an empty text is none).
- The error an app sets on a text field is no longer erased by the field's
  own validation, and the date, time, date range and color fields no longer
  overwrite it: the two are separate sources and the app's shows first.
  `is_invalid()` of `Md3NumberField`, `Md3DateField`, `Md3TimeField` and
  `Md3DateRangeField` is also true while the app's error is set.
- The messages of the e-mail and required validation of a text field are
  the localized `UiStrings` texts instead of fixed English.
- `Md3Autocomplete` paints its loading state with the kit spinner at the end
  of the field (in `render_overlay`) and reports `busy`; it no longer holds a
  `Md3LoadingIndicator`.
- `inputs::support_row_height` now lives in `widget_kit::field_status` (the
  old path re-exports it).
- `Md3Questionnaire` hands the required flag and the error of a question to
  the inputs it builds; a radio group, a text field and a text area show the
  message on their own line instead of a separate text.
- The tree view, the tree grid and the data grid (rows and column headers)
  start a drag at the system's drag distance (`drag_threshold_dp()`, 4 dp by
  default) instead of a fixed 6 dp, and their row drags run on the shared
  drag session.
- `ThemeManager::set_config` and `from_config` store the configuration in
  range (`DesignConfig::sanitized`: state-layer opacities, interaction
  effects, elevation, font settings, the motion spec normalized), as the
  single setters do. A value that is not a number written into a field no
  longer makes every later theme change take a new revision.
- `CssContext::same_as` compares the two contexts in place, and two
  `MotionSpec` with nothing set are equal by their mask alone: less work per
  clean retained widget on a layout pass.

- `Md3ToggleButton`, `Md3IconButton`, `Md3Chip`: `on_change` is private,
  set with `with_on_change`.
- `Md3IconButton::toggleable(selected_icon)` no longer takes the state;
  `with_selected(impl Into<Prop<bool>>)` sets it two-way, like
  `Md3ToggleButton` and `Md3Chip`.
- `Md3Switch`: `with_thumb_icon(icon)` is the thumb icon in both states, or
  the unselected one when `with_selected_thumb_icon(icon)` is set;
  `thumb_icon_for(selected)`.
- `with_async_validator` / `set_async_validator` take the delay in `u64`
  milliseconds, like `Md3Autocomplete::with_delay_ms`.
- `Md3List`, `Md3ButtonGroup`, `Md3SegmentedButton`: the indices of a
  multiple selection are `with_selected_indices(impl Into<Prop<Vec<usize>>>)`,
  two-way, as on `Md3Select`.
- `Md3Select::set_selected_index` / `set_selected_indices` return
  `Result<(), SelectIndexError>`.
- `Md3Select` with a filter: the typed text is the combobox's value and the
  number of matches is announced politely (the APG editable combobox); the
  filter has no node of its own.
- `Md3Select` caches each option's height per width, metrics and mode: a
  filter keystroke measures nothing again.
- The minute step of the time limits is a grid within each hour (0, step,
  2*step, ...), shared by `clamp`, `allows`, the wheel and the dial; steps run
  from 1 to 60.
- A deferred focus request belongs to one window: another window's layout
  neither takes nor spends it.

- Docking: a drag over another workspace tries the layout model once per
  group and zone (cached until the model changes) instead of on every move.
- `Md3CodeEditor` with word wrap re-wraps only the edited lines, through the
  same wrap cache as `Md3TextArea`; one long line wraps in linear work.
- `Md3TreeGrid` announces the filter count only when the filter changes,
  not on every refresh or edit, and refilters without cloning labels or
  child lists.

- `FileDropTarget` and `Md3FileDropZone` have the shape of `Md3DropTarget`:
  `with_on_drop(Fn(&FileDropBatch, DropInfo))`, `is_over()`,
  `with_file_extensions(..)` (`FileDropTarget::with_extensions` and
  `is_hovering`, `Md3FileDropZone::{is_drag_over, set_drag_over,
  with_drag_over}` renamed). `FileDropBatch::position` is a `LogicalPoint`.
- Dragging thousands of files in publishes, routes and redraws once per
  position event or idle point instead of once per file;
  `FileDropBatch::label` lists three names and a count.
- Vendored winit: X11 sends `HoveredFileMoved` after `HoveredFile`, only
  when the point changes, and asks the window origin once per drag; macOS no
  longer re-reads the file names on each update and skips repeated points.
  The host routes nothing before the first real position (Wayland keeps the
  cursor fallback).
- "Outside" (`DragEnd::outside`, `drag_exit`) is measured against the window
  bounds the host sets, not the root widget's box.

- Menus publish a nested tree (APG menu button and menu bar): the items of
  `Md3MenuButton`, `Md3ContextMenu` submenus, `Md3MenuBar`,
  `Md3TieredMenu`, `Md3MegaMenu` (a `Group` per column), `Md3FabMenu` and
  the breadcrumb, chat bubble and diff view menus sit inside their `Menu`
  node; an open submenu's `Menu` sits beside the item that opens it.
  `Md3ContextMenu::push_menu_nodes` is the one way to emit them
  (`push_tree_nodes` is private). `Md3FabMenu` gains a `Menu` node,
  `has_popup` and `controls`.
- `Md3SegmentedButton::new` returns `Result<Self, SegmentedButtonError>`.

- Errors carry their domain everywhere: every public fallible function
  that returned `&'static str` or `String` now returns a named type with
  Display, `Error` and `source()` (closures and traits the app implements,
  such as validators, `WorkspaceStorage` and `SavedStateStore`, still hand
  back the app's own text). `Md3Chart::export_png` and
  `Md3Plot::export_png` return `ImageError`. `api_contract` fails on a new
  public function whose return type has a bare text error, signatures over
  several lines included. md3-design and core: `UiMetricsError`,
  `GpuRecoveryPolicyError`, `TextCacheBudgetError`, `FontLoadError`. GPU,
  platform and host: `GpuAdmissionError`, `MemoryBudgetError`,
  `GpuProfilerError`, `TextureReadbackError`, `RenderError`,
  `FileDialogError`, `ShellRevealError`, `WindowCaptureError`,
  `WindowPresentError`, `VideoMemoryError`, `FrameCaptureError`,
  `PresentedFrameReadError`, `PanelDockingError`, `WindowIconError`,
  `GpuCompletionError`; `HostError::Gpu` carries `GpuAdmissionError` and
  Android's missing app is `HostError::MissingAndroidApp`. MCP, web and
  data: one `JsonParseError` (line, column, offset) for the MCP, declarative
  and glTF readers, one `KeyChordError` (the core one, shared by the MCP
  `press_keys` tool), `McpTokenFileError`, `McpCaptureError`,
  `XmlWellFormedError`, `CellValueParseError`, `DockPersistenceError`,
  `DockHistoryError`, `DockMoveError`, `PanelFactoryError`,
  `GridExportError`; iron-web's `ScreenSession` returns
  `ScreenLoadError`/`SessionError` (the JavaScript text is unchanged).
- Revision 84 (three independent audits of the cycles after the gap
  program, reports in `docs/revisao-84/`):
  - Every public error enum is now `#[non_exhaustive]` (56 older ones
    gained it; the three channel errors are documented closed sets), and
    every widget error translates through `to_string_in(locale)`:
    `DateLimitError`, `TimeLimitError`, `TypedDateError`,
    `SegmentedButtonError` and `SelectIndexError` joined, with three new
    `UiStrings` keys in all six locales. The 3D scene's `RenderError` is now
    `SceneRenderError`, so no two public error types share a name.
  - One key-chord reader: the MCP `press_keys` tool reads chords with
    `KeyChord::parse_scriptable` and reports the core `KeyChordError`, which
    gains `NotScriptable(KeyCode)`; `Ctrl+A+B` is refused (it was read as
    `Ctrl+B`) and `KeyChord::parse` accepts zero-padded function keys (`F01`).
  - JSON errors keep their position end to end: `GltfError::Json` and
    `ScreenLoadError::Json` carry the reader's `JsonParseError` and return it
    from `source()`. `ScreenLoadError` gains `Toml(TomlError)` and
    `TooLarge { size, limit }`, its `Io` holds the `io::Error`, and
    `position()` gives the line and column. `GltfError` gains `NotUtf8`.
  - One JSON error and value type: the reader's error is `JsonParseError` at
    its origin, `MAX_INPUT` lives only as `Json::MAX_INPUT`, glTF's
    `parse_json` returns the shared `JsonValue`; iron-web's JavaScript API
    reports every error with its `Display` text.
  - Docking errors (`DockMoveError`, `DockPersistenceError`,
    `DockHistoryError`, `PanelFactoryError`), `GridExportError` and
    `CellValueParseError` gain `to_string_in(locale)` in the six built-in
    locales; `RestoreLayoutError::Factory` no longer mixes English into
    other languages.
  - `GridError` implements `Display` and `std::error::Error`, with named
    sources: `Clipboard(Arc<ServiceError>)` and the new `GridWriteError`.
  - Every public error enum is `#[non_exhaustive]` (rule in
    `convencoes-de-api.md`; older ones are listed in a guard test that only
    shrinks).
  - `PlatformError::System(SystemError)` (code `"system"`) carries a platform
    crate's named error whole; `downcast_ref::<T>()` and `source()` reach it.
    The Windows services return it for file dialog, reveal, window
    capture/present, video memory and busy/OS clipboard failures, and
    `ServiceError::{Clipboard, FileDialog, OpenUrl}` hold the `PlatformError`
    instead of its text (same message).
  - `Md3List`, `Md3ButtonGroup` and `Md3SegmentedButton::set_selected_indices`
    return `Result<(), SelectIndexError>` like `Md3Select`: an index with no
    item refuses the whole call. `Md3SegmentedButton::set_selected(index,
    bool)` is renamed `set_segment_selected`.
  - Re-exports beside their siblings: `iron_mcp::McpCaptureError`,
    `window::{FrameImage, PresentedFrameReader, PresentedFrameReadError}`,
    `text::TextCacheBudgetError`.
  - Accessibility: every widget that opens a menu (`Md3ChatBubble`,
    `Md3Breadcrumb`'s "…", `Md3DiffView`, `Md3MenuBar`, `Md3MegaMenu`,
    `Md3TieredMenu`, menu button) declares `has_popup`, points to the open
    `Menu` through `controls`, and the focused widget and the `Menu` node
    carry the lit item as the active descendant. `push_menu_nodes` moved to
    the kit trait `widget_kit::menu_nodes::MenuNodes` and returns a
    `MenuLink`; `link_trigger` sets the same trigger semantics everywhere.
  - The grid's menu export announces the written file ("Exported to
    sales.csv") and reports a write failure on the dialog thread to
    `with_on_error` on the next tick (it was dropped).
  - Debug builds: the focus-parts check of overlay collects ends even when a
    failure boundary catches a panic in the middle (the walked list no
    longer grows every frame after one).
- The sorted-key `Json` value and its writer live once, in
  `iron_engine_runtime::common::json`; `iron_mcp::json::Json` and
  `iron_engine_ui::declarative::json::Json` re-export it.

### Fixed

- A drag whose window was occluded, minimised or closed kept running; it is
  cancelled now, whatever started it.
- `DockWorkspaceView` collected the tab groups of a workspace nested in one
  of its panels as its own drop zones.

- Tab or blur after Enter with an async validator dropped the held submit;
  a blur with the same text keeps the pending run.
- The async validator's error was not announced; it is, politely, when it
  appears or changes.
- A modal ignored a marked `Md3RangeSlider`, and its thumbs were outside the
  modal's focus trap.
- A control marked for autofocus in a secondary window lost the request
  while the main window laid out.
- Screen readers read `Md3Select`'s list as empty: its options were siblings
  of the list instead of its children.
- Moving the year on the date wheel or the year grid kept the month number
  in lunisolar calendars (Hebrew Nisan became Iyar); it keeps the month.
- Leaving the date picker's input mode with the toggle dropped a valid typed
  date; it is taken. Blur and Enter report the date only when it changes.
- `TimeLimits::clamp` could return a time `allows` refused (a step that does
  not divide 60); a step of 45 was cut to 30.
- Typed ROC, Japanese and other non-Gregorian dates were taken only on Enter;
  they are taken once the year cannot grow into another allowed date.

- Docking announced only a panel docked in its own workspace; a floated
  panel, a panel torn off into a window and a panel docked in another
  workspace are announced too.
- `Md3TreeGrid`: Tab after a commit that hid the edited row under a filter
  went to the wrong row; it goes to the next listed node.

- A drag of files from the system could leave the session open (a fast X11
  drop before the selection arrived, a URI list that failed to parse, a
  Windows drop of an invalid hover), which refused every drag of the app.
  winit now ends every hover with the files or a cancel; a press in the app
  cancels a host session, a release marks it stale, the host ends a stale
  session at its idle point, and `start_drag` replaces it.
- A keyboard drag cleared the `DropHint` a target published as it was
  entered, so the zone was not highlighted.

- A persistent `Md3TooltipBox` without actions covered the window while
  shown: the first press elsewhere only closed it and the page lost its
  hover. The press now reaches the control under it and closes the tooltip.

- `Md3ColorField::with_picker`, `with_id` and `with_controller` rebuilt the
  text field and dropped status, validators, autofocus and input settings
  set before them; the order of the builders no longer matters.
- Window capture and the present overlay clear the thread's last error
  before each Win32 call, so `Os { code }` is never a stale code (0 when
  the call gave no reason), and a failed `CreateCompatibleDC` is named as
  such instead of `CreateDIBSection`. A page without a `document` reports
  `PresentedFrameReadError::SurfaceMissing`.
- Tab in a modal dialog did not reach the bezier editor's handles and
  preset chips nor the toast host's toasts; the failure boundary and the
  devtools inspector pass `visit_focus_parts` through.

- `present_window_rgba` on a handle that is not a window returned
  `OtherThread` and lost the Win32 code; it now returns
  `WindowPresentError::Os { call: "GetWindowThreadProcessId", code }`
  (1400), and `OtherThread` means only a window owned by another thread.
- `OrderedRenderer::resize` past the budget or the device limit returned
  `SceneOverBudget` on the half-float/High path; every over-budget resize
  now returns `RenderError::ResizeOverBudget` and keeps the old size.
  Both found by new tests that trigger the real OS and GPU failures.

### Removed

- `DomEventKind::FileDragEnter`, `FileDragLeave` and `FileDrop`: files of
  the operating system are a drag session (no adapter).
- `DockDragSession` and `DockWorkspaceView::drag_session` (replaced by
  `DockPanelDrag` and `panel_drag`); `DockDragSession::render_overlay`.
- `WinitApp::inject_file_event` (replaced by `inject_file_drag`).
- The host's continuous tab drag between windows and its docking preview
  (the session routes tabs between windows and paints the zone).

- The keyboard focus ring was invisible on components filled with the focus
  color. It is now drawn outside the shape on filled and tonal buttons and
  icon buttons, the FAB (also in the FAB menu and the floating toolbar), a
  checked checkbox, a switch that is on, a selected toggle button and the
  slider handle. The ring is no longer clipped to the widget box.

## [0.2.3] - 2026-12-12

### Changed

- `iron-engine-runtime` JSON writing is faster with byte-identical output:
  `escape_into`/`quote` copy runs of plain text at once and scan 8 bytes at a
  time (about 2.9x on long text); `JsonWriter::number`/`integer` and the Chrome
  Trace export write numbers in place (about 1.8x).
- A `MainHandle::post` made while the main conductor drains no longer calls
  the wake notifier: the end of the drain wakes once if work is left.
- `block_on` re-polls only when the future's waker fires; a bare
  `Thread::unpark` of its thread no longer forces a poll.

### Fixed

- A panicking job in `MainConductor::drain` no longer leaves listeners,
  timers or posts made during the drain without a wake-up.
- A main-thread listener cancelled from another thread could keep its source
  and closure alive; they are now dropped.
- When a message of a threaded `Conductor` panics, replies of messages already
  taken from the mailbox resolve only after the conductor reads as closed.
- `block_on` no longer polls the future after spurious wake-ups of its thread.

## [0.2.2] - 2026-12-08

### Changed

- Every anchored popup (menu, submenu, select list, autocomplete, tooltip,
  popover) keeps 8 dp from the window edges: `Anchored::resolve` places it
  inside `Anchored::usable_viewport`, and `Anchored::VIEWPORT_MARGIN` names the
  distance. Before, a popup could end flush with the edge.

### Fixed

- A `Md3Select` list that has to scroll opens with whole options: its height
  ends on an option, so the last visible one is no longer cut until scrolled.

## [0.2.1] - 2026-12-08

### Added

- Glass can be tuned by the theme and by the piece. `GlassTuning` (blur, tint
  opacity, saturation, adaptive tint, lens, specular, light angle; every field
  optional) is set per glass variant with `DesignConfig::with_glass_tuning` and
  `ThemeManager::set_glass_tuning`, and per piece with
  `Md3Material::with_glass_tuning`. Order of application: variant preset, theme,
  piece, dimming, pointer glow, opacity policy. Reduced transparency and high
  contrast always win over the tuning.
- Glass has its own border. `MaterialStyle::border_width` and `border_color` are
  drawn by the shader inside the glass shape (same radius, lit by the border
  light and the pointer glow). `Md3Material::with_border`, `set_border`,
  `clear_border` and `with_style_slot`; a border set once on a theme slot
  covers every piece naming that slot, and the piece wins. High contrast draws
  one line (the theme outline).
- `KeyedList::with_item_style` and `set_item_style`: the animated wrapper of
  each item takes its own layout style (for example absolute with inset 0, or a
  percentage height), in any order with `with_layout_transition`.
  `Md3Animated::set_layout_style`.
- `TextFieldVariant::Plain` for `Md3TextField` and `Md3TextArea`: no outline,
  fill or indicator, for a box that already has a frame. The label becomes a
  hint while the value is empty and the theme focus ring still shows.
- `PopupHost::layout_popup`: what a host takes from a layout (carry, metrics,
  placement, glass, reduced motion), public for custom popups.
- Old names return as `#[deprecated(since = "0.2.1")]` methods that forward to
  the new ones (see the migration table below): `WinitApp::on_close_requested`,
  `WinitApp::on_unhandled_key`, `FileDropTarget::on_drop`, `with_style` on
  `KeyedList`, `Md3Material` and `ThemeScope`, and `Md3CopyButton::with_labels`.
  They are not in the prelude; the compiler warning names the replacement.
- MCP: `click` with `x` or `y` now answers with the hint "for a point, use
  pointer {x, y, action: \"click\"}" (the call is still refused; one tool per
  case).

### Changed

- `Md3Select::set_selected_index` called before the options exist keeps the
  index as pending and `set_options` applies it as soon as the list has that
  option, so the order of the two calls no longer matters. An index outside a
  non-empty list is still rejected with an error.
- Behavior change: with an `Md3Select` open, the rectangle of the widget is
  only the header. The option list opens on the overlay layer through
  `PopupHost` (like the menu): downwards, upwards when there is more room, or
  limited to the visible height and scrollable (wheel, arrows, Home, End,
  PageUp, PageDown). The accessibility tree lists only the visible options,
  clipped by the list. The open focus ring follows the `Select` slot.

## [0.2.0] - 2026-12-07

The style reform (corners, fill, border, elevation and material come from the
theme), the code-review adjustments and the polling-free runtime changed the
public API. Items marked "0.1.0" were already gone from the 0.1.0 tag; the
others changed between 0.1.1 and 0.2.0.

### Migration (before -> 0.2.0)

| Before | 0.2.0 | Since |
| --- | --- | --- |
| `use iron_engine_ui::prelude::*` for motion and GPU items | `prelude::motion::*` and `prelude::gpu::*` | 0.1.0 |
| `TestTagExt` from the prelude | `iron_engine_ui::core::test_tag::TestTagExt` | 0.1.0 |
| `WinitApp::on_close_requested(f)` | `with_on_close_requested(f)` | 0.1.0 |
| `WinitApp::on_unhandled_key(f)` | `with_on_unhandled_key(f)` | 0.1.0 |
| `FileDropTarget::on_drop(f)` | `with_on_drop(f)` | 0.1.0 |
| `Md3CopyButton::with_labels(a, b)` | `with_label(a).with_copied_label(b)` | 0.1.0 |
| `with_style(FlexDivStyle)` on `KeyedList`, `Md3Material`, `ThemeScope` (also `Md3Transform`, `Md3Animated`, `Md3Image`, gesture wrapper, `FullscreenView`, `FileDropTarget`, `SelectableTile`, `ColorPicker`, `Md3Card`, navigation) | `with_layout_style(FlexDivStyle)`; `with_style` now takes a `StyleOverride` on the widgets that read the theme slot | 0.2.0 |
| field `Md3Select::selected_index` | `selected_index()` to read, `set_selected_index(Some(i))` to write | 0.1.0 |
| `with_color_role(\|s\| s.error)` (a function of the scheme) | `with_color_role(ColorRole::Error)` (`md3_design::ColorRole`); also `Md3Card::surface(ColorRole)` | 0.2.0 |
| `DesignConfig::with_glass_chrome(bool)`, `ThemeOverride::with_glass_chrome`, field `glass_chrome`, `ThemeManager::set_glass_chrome` | glass is a material of the slot: `with_surface_group(group, patch)` or `with_slot_style(slot, patch)` | 0.2.0 |
| `DesignConfig::with_popup_surface(PopupSurface)`, `ThemeManager::popup_surface` / `set_popup_surface` | `with_surface_group(SurfaceGroup::Floating, patch)` (fill, border, material of every floating surface) | 0.2.0 |
| MCP `click` with `{x, y}` | `pointer {x, y, action: "click"}` | 0.2.0 |

`with_glass_chrome` and `with_popup_surface` have no deprecated alias: a
boolean or a single surface does not map one to one onto the slot patches, so
the replacement has to be chosen by the app.

### Removed or replaced (0.1.1 -> 0.2.0)

- `md3_design::PopupSurface` and `ElevationTokens` are gone (see the table and
  `ElevationConfig`).
- Fixed corner radii left the components: `Md3Card::with_corner_radius`,
  `BUBBLE_RADIUS`, `BUBBLE_JOINED_RADIUS`, `TOGGLE_BUTTON_SQUARE_RADIUS`,
  `TOGGLE_BUTTON_PRESSED_RADIUS`, `SKELETON_CORNER_MEDIUM_DP`, the
  `ComponentMetrics` fields `corner_radius` and `fab_corner_radius`, and the
  public radius fields of `IconButton`, `ButtonGroup` and the menu cascade.
  Corners come from the theme scale (`DesignConfig::with_corner`) or a slot
  patch (`with_slot_style`).
- `Md3Card` fields (`id`, `variant`, `is_hovered`, `corner_radii`,
  `bg_color_override`, `children`) are private; use `variant()`,
  `is_hovered()`, `set_hovered()` and `with_bg_color()`.
  `Md3Card::resolve_elevation` now takes the `ThemeManager`.
- Surface primitives lost their color fields and the function-pointer roles
  (`bg_role`, `border_role`, `color_role`, `with_bg_role`, `with_border_role`,
  `text_on_inverse`); use `FillRole`, `BorderRole` and `ColorRole`.
- `Md3Select` takes `with_accessible_label` for a name different from the
  visible text, and `SelectDensity` is in the prelude.
- Runtime: timers and `block_on` no longer poll. In release, `block_on` asks its
  future again at least once a second, so a future that forgets its waker is
  delayed instead of hanging the app.
