# iron-components-data

Material Design 3 data components of Iron Engine UI. Moved out of `iron-components`; `iron-components` re-exports every module at its old path (`iron_components::widgets::data_grid`, `iron_components::widgets::data_grid_model`, `iron_components::widgets::tree_view`, …) and every item (`iron_components::widgets::Md3DataGrid`, …).

- Grid: `Md3DataGrid`, its model (`ColumnState`, `ColumnFilter`, `EditHistory`, delimited codec, aggregates) and `Md3Paginator`.
- Hierarchies: `Md3TreeView`, `Md3TreeGrid`.
- Long collections: `Md3VirtualList`, `Md3VirtualGrid`, `KeyedList`.
- Containers: `Md3Card`, `Md3InternalWindow`.

The `components-data` feature (default on) builds the grid, its model, the paginator, the tree view, the treegrid and the virtual list/grid; the containers and the keyed list are always built.

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-controls` (buttons, inputs, number field, menus, popover, checkboxes, lists, virtual list, text, skeleton, empty state), `iron-engine-core` (widget trait, layout, scene, events, locale) and `md3-icons` (colors, springs and symbols), `iron-platform` (storage contracts of the docking UI, optional: feature `docking-ui`) and `iron-platform-detect` (user-data directory, optional: feature `persistence-fs`).
