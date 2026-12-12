# Changelog

All notable changes to Iron Engine UI are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
semantic versioning (before 1.0, a change of the middle number may break the
public API).

## [Unreleased]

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
