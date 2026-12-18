# md3-charts

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-core` (canvas, scene, theme, locale).

Material Design 3 charts for Iron Engine UI.

- Kinds: line, area, bar (grouped), scatter, pie and donut, with variations (stacked, 100 %,
  horizontal, stacked area, step and smooth lines, bubble, combo with secondary axis).
- Kinds on the `Md3Plot` frame: histogram, box plot, sparkline, gauge, heatmap, radar,
  candlestick, funnel, treemap, sankey and gantt.
- Scales: linear, time (UTC) and category, with "nice" ticks.
- Legend, tooltip, spring entry animation (`md3_design::motion`), series colors from the theme in HCT.
- Accessibility: a summary description plus a hidden, keyboard-navigable data table.
- Zoom and pan by mouse (Ctrl + wheel, pinch, drag) and keyboard (`+`, `-`, `0`, Shift + arrows).
- Export: CSV of the data; PNG of the plot with the `image-png` feature.

The plot is rasterized on the 2D canvas (`iron_engine_core::scene::Canvas2D`) and drawn as an
external texture, so native and web hosts share the same path. It is re-rasterized only when the
data, size, theme, zoom or entry animation change; hovering never re-rasterizes. Inside a host, the
CPU rasterization is a job of the conductor's compute executor: the paint keeps the surface it has
and adopts the new pixels when the job wakes the widget (on the GPU backend the plot is recorded as
a vector scene in place, which takes microseconds).

Enabled in the facade with the `charts` feature of `iron-engine-ui` (off by default):
`iron_engine_ui::charts::{Md3Chart, Series, XAxis, ChartKind}`.
