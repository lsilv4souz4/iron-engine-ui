# iron-controls

Basic Material Design 3 controls of Iron Engine UI. Moved out of `iron-components`; `iron-components` re-exports every module at its old path (`iron_components::widgets::actions`, `iron_components::widgets::inputs`, `iron_components::widgets::menus`, …) and every item (`iron_components::widgets::Md3Button`, …).

- Actions: `Md3Button`, `Md3Fab`, `Md3IconButton`, `Md3CopyButton`.
- Inputs: `Md3TextField`, `Md3Select`, `Md3InputGroup`, `Md3NumberField`, `Md3Autocomplete`.
- Selection: `Md3Checkbox`, `Md3Switch`, `Md3Chip`.
- Lists and menus: `Md3List`, `VirtualList`, `Md3ContextMenu`, `Md3MenuBar`, `Md3TieredMenu`, `Md3MenuButton`, `Md3Accordion`.
- Popups: `PopupHost`, `Md3Popover`.
- Content and feedback: `Md3Text`, `Md3Image`, `Md3Avatar`, `Md3BadgedBox`, `Md3InlineAlert`, `Md3EmptyState`, `Md3FailureBoundary`, `Md3StatusBar`, `Md3Skeleton`, `Md3LoadingIndicator`, `Md3CircularProgress`, `Md3LinearProgress`, `StateObserver`.

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget trait, layout, scene, events, locale) and `md3-icons` (colors, state opacities, springs and symbols), `iron-platform` and `iron-platform-detect` (native menus and the platform services).

## Building blocks (`widget_kit`)

Building blocks shared by the Material Design 3 widgets of Iron Engine UI. Moved out of `iron-components`; `iron-components` re-exports every module at its old path (`iron_components::services`, `iron_components::widgets::scroll`, `iron_components::widgets::primitives`, `iron_components::widgets::pagination`, …).

- `primitives`: `Md3Surface`, `Md3Icon`, `Md3Divider`, `Md3Badge`.
- `scroll`: `Md3ScrollView`, `Axes`, `ScrollState`.
- `pagination`: the `Pagination` model.
- `style`: `StyleOverride`, `resolve`, `corners`, `paint_surface`, `focus_ring`: the per-instance style over the theme (theme, then `ThemeScope`, then this setter). A widget names its `StyleSlot` and keeps no radius, fill, border or elevation of its own; `iron-engine-ui/tests/style/no_style_literals.rs` fails if a literal comes back.
- `services`: `ClipboardService`, `FileDialogService`, `OpenUrlService`, the widget clipboard.
- `icon_lookup`: `symbol_codepoint` and `warn_icon_once`, the one rule for a Material Symbol name typed by an app (a wrong name draws nothing and warns once per name in debug builds).
- Support for other widgets (hidden from the docs): state layers and interaction flags, overlay core (focus trap, scrim, light dismiss), transparent anchor wrappers, popup state carried across rebuilds, glass chrome, tab chrome, progress painting, and the `with_id` / `with_disabled` builder macros.


