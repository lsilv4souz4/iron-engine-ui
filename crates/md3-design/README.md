# md3-design

**Depends on:** `iron-thread-store` (per-thread values), `md3-icons` (icon symbol styles).

A single crate with the color science (`color`), the tokens (`tokens`), the motion engines (`motion`) and the design configuration.

The "central CSS" of Iron Engine UI: **one place defines the look** of all components. The crate brings together theme, tokens, shape, motion and the component measurements, and does not depend on the GPU, the window, layout or native accessibility. It compiles for `wasm32-unknown-unknown`.

Rules that apply here: configuration only in Rust code, checked at compile time, with no theme file; only Material 3, with tokens generic enough not to close the door on other styles.

## Parts

| Type | What it is for |
|---|---|
| `DesignConfig` | What the application chooses: seed color, scheme variant, contrast, light/dark, density, text scale, shape family, typography, motion (Standard/Expressive), reduced motion, reduced transparency and component measurements. |
| `DesignTokens` | The configuration resolved into typed values: color roles, typography, shape, elevation, motion, state layers, spacing and `ComponentMetrics`. `to_css_vars()` generates the CSS variables. |
| `ThemeManager` | Holds the configuration, the system preferences (high contrast, animations, transparency) and the resolved tokens. It is what widgets receive when painting. |
| `UiMetrics` / `UiDensity` | Validated text scale and density; they carry the theme's `ComponentMetrics` to each widget. |
| `ComponentMetrics` | Measurements that used to be loose constants in the widgets: menu item height, title bar, resize handle, docking tab bar, touch target, tabs, snackbar. |
| `CornerGeometry` / `ShapeTokens` | Shape family (circular or continuous) and the corner radius scale. |

Submodules: `md3_design::color`, `md3_design::tokens`, `md3_design::motion` and `md3_design::icons`.

## Example

```rust
use md3_design::{
    color::Argb, ComponentMetrics, CornerGeometry, DesignConfig, ThemeManager, UiDensity,
};

let mut components = ComponentMetrics::MATERIAL3;
components.menu.item_height = 40.0;

let config = DesignConfig::default()
    .with_seed(Argb::from_rgb(0x00, 0x6A, 0x60))
    .with_density(UiDensity::Comfortable)
    .with_shape_family(CornerGeometry::Continuous)
    .with_components(components);

let theme = ThemeManager::from_config(config)?;
assert_eq!(theme.ui_metrics().components().menu.item_height, 40.0);
assert_eq!(theme.corner_geometry(), CornerGeometry::Continuous);

// The same choices, as CSS variables.
let vars = theme.tokens().to_css_vars();
assert!(vars.contains(&("--iron-comp-menu-item-height".into(), "40dp".into())));
# Ok::<(), md3_design::UiMetricsError>(())
```

A seed taken from a picture, and squarer corners:

```rust
use md3_design::{
    color::{quantizer::extract_seed_colors_scored, Argb},
    tokens::shape::CornerRole,
    DesignConfig, ThemeManager,
};

// The picture as opaque ARGB pixels; 128 x 128 is enough.
let picture = vec![0xFF00_6A60_u32; 128 * 128];
let seeds = extract_seed_colors_scored(&picture, 4);
let seed = seeds.first().copied().unwrap_or(Argb::from_rgb(0x42, 0x85, 0xF4));

let config = DesignConfig::default()
    .with_seed(seed)
    .with_corner(CornerRole::Medium, 8.0);
let theme = ThemeManager::from_config(config)?;
assert_eq!(theme.scheme().primary.a(), 255);
# Ok::<(), md3_design::UiMetricsError>(())
```

With the `iron-engine-ui` facade, hand the theme to the window with `WinitApp::with_theme(theme)`.

## How components read the theme

- **Painting:** every widget receives `&ThemeManager` in `render`; colors come from `theme.scheme()` (or `theme.tokens().color`), the shape family from `theme.corner_geometry()`.
- **Style:** corners, fill, border, material and elevation come from `theme.slot(StyleSlot, height)`, never from literals in the widget. Order: theme (built-in table, group and slot patches, corner scale), then `ThemeScope` (`ThemeOverride::with_corner_scale`, `with_surface`, ...), then the instance setter (`StyleOverride`). Guarded by `iron-engine-ui/tests/style/no_style_literals.rs`; see `docs/referencia/tema.md`.
- **Layout:** `render_widget_tree` copies `theme.ui_metrics()` into the `CssContext`. `UiMetrics` carries the text scale, the density and the `ComponentMetrics`, so a widget reads `self.metrics.components().menu.item_height` in layout, painting and events, always with the same value.
- **Density and text scale** are still applied by `UiMetrics::row_height` and `UiMetrics::padding` over the default token values. The values of `ComponentMetrics::MATERIAL3` are exactly the old constants, so pixels do not change.

## CSS variables

`DesignTokens::to_css_vars()` returns `(name, value)` pairs in a stable order:

- `--md-sys-color-*`: 34 color roles (hex);
- `--md-sys-elevation-level0..5`, `--md-sys-shape-corner-*`, `--md-sys-typescale-*-{size,line-height,weight,tracking}` (sizes already multiplied by the text scale), `--md-sys-state-*-state-layer-opacity`, `--md-sys-motion-spring-*-{stiffness,damping}`;
- `--iron-sys-*` (shape family, motion, density, text scale, reduced transparency, spacing) and `--iron-comp-*` (component measurements, in dp).

In the facade, `CssVarRegistry::from_design_tokens` and `CssVarRegistry::sync_design_tokens` fill the CSS module registry from these pairs.

## Current limits

- Internal constants of some components (radio ring and dot, slider track, segmented button padding) still live in the widgets themselves.
- `DockSplitView::new` and the edge zone of docking drag use the default values of `ComponentMetrics::MATERIAL3`, because they do not receive the theme.

## `color`

Material Design 3 color science for Iron Engine UI: HCT and CAM16 color spaces, OKLCH, tonal palettes, dynamic light and dark schemes with four contrast levels, the semantic color roles and seed extraction from images. Pure Rust, no third-party crates.

## `tokens`

Official Material Design 3 design tokens as typed Rust: type scale, shapes and corner morphing, tonal elevation and shadows, state-layer opacities and window size classes.

## `motion`

Material Design 3 motion engines: analytic springs with the Expressive presets, cubic Bezier easing curves, decay and fling, ripple, path morphing, and the calendar, time-dial and carousel keyline engines used by the components.
