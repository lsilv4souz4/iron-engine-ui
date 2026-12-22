# iron-layout

The Iron Engine UI layout engine.

- **Flexbox** modelled on Yoga's algorithm: its layout steps, sizing modes (`StretchFit`, `FitContent`, `MaxContent`) and measurement cache. Where Yoga deviates from the CSS specification, the specification wins, so results match the browser.
- **CSS Grid**, which Yoga does not have.
- **Native direction:** in RTL, rows flow from the right and `start`/`end` edges swap sides, with no code in the widget.
- **Edges:** margin, padding, border and insets are set by physical side, by logical side (`start`/`end`) or by collection (`horizontal`, `vertical`, `all`), with Yoga's precedence.

| Area | Contents |
| --- | --- |
| Tree | Node tree with generational ids, styles, lengths, edge resolution, dirty marks |
| Single-line flexbox | Single-line flexbox: flex basis, flexible lengths (CSS §9.7), automatic minimum size, justification, cross alignment and stretch, auto margins, gap, min/max, box sizing, percentages, rounding to the pixel grid |
| Wrapping | Wrapping (`wrap`, `wrap-reverse`), line breaking at the available or maximum size, `align-content`, row and column gaps between lines, min-content size of a wrapping container |
| Measurement and baselines | Content measure per node (content-box sizes, capped by the maximum like Yoga), baseline functions, baseline alignment in rows from the first line only, reference baseline, `aspect_ratio`, `display: none` |
| Positioning | Relative and absolute positioning with insets (percentages of the containing block); the containing block is the nearest positioned ancestor, as in CSS; static position of absolute nodes (as the only flex item of their parent); positioned root; native RTL |
| Incremental layout | Incremental layout like Yoga: per node, the last layout and a ring of 8 measurements, reused by Yoga's rules (same input, an imposed size equal to the cached one, a max-content result that still fits, a looser room that still fits); a change clears only the node and its ancestors; unrounded layouts kept apart from the rounded ones; work counters (`stats`) |
| CSS Grid | CSS Grid: explicit and implicit tracks, `repeat()` with `auto-fill`/`auto-fit` (empty tracks collapse with their gaps), auto-placement (sparse and dense, by row or column), the track sizing algorithm (CSS Grid §11: intrinsic sizes by span with the specification's space distribution, flexible tracks, maximizing, stretching `auto` tracks), §12.1 rerun when items depend on the rows (aspect ratio, percentage heights), percentage tracks and gaps that resolve once an `auto` size is known, content distribution, item alignment with `justify-self`/`align-self` (`self-start`/`self-end` follow the item's direction), absolute items in their grid area (also when hoisted through `static` children), native RTL |
| Named lines and areas | Line names (`[a b]`, also inside `repeat()`), named areas (`grid-template-areas`, validated, growing the explicit grid and naming their `-start`/`-end` lines), placement by name (`name`, `N name`, `span N name`, with the implicit lines counting as named), for in-flow and absolute items |
| Integration | `iron-engine-core`'s `LayoutEngine` lays out with iron-layout and its public layout types are this crate's (`NodeId`, `LayoutError`, `Style` as `LayoutStyle`); Taffy is out of every product dependency. |
| Application API | Yoga functions for app creators: new `FlexDivStyle` fields and shortcuts, logical sides, text baseline, RTL rows mirrored by default, full layout in declarative screens (JSON and TOML), and the C, Python and JS/Node bindings with their `.d.ts` |

## Tests

The `tests/yoga_*.rs` files are Yoga's layout tests (generated in Chrome), ported by `tools/port-yoga-tests.mjs`. See `tests/NOTICE-yoga.md`. All 1,056 ported cases (LTR and RTL) pass. The 10 size-keyword cases (`max-content`, `stretch`) and the 16 that need `display: contents` pass too.

The `tests/chrome_grid_*.rs` files are Taffy's grid fixtures laid out by the local Chrome, ported by `tools/port-chrome-tests.mjs`. See `tests/NOTICE-taffy.md`. Each fixture gives four tests (border-box and content-box, LTR and RTL). All 2,032 active tests pass. Grid baselines, `safe` alignment, subgrid and the size keywords (`min-content`, `max-content`, `fit-content`, `stretch`) are supported. Of the ignored ones, 172 are **refused by design** and say so in their ignore message: 100 need more than 1,000 grid lines (`MAX_TRACKS`), 48 a `scrollbar-gutter` (Iron's scroll bars are overlays), 16 block layout and 8 vertical writing modes. 4 wait for a baseline-shim detail and 4 are a fixture Taffy disables upstream, whose Chrome result we do not follow.

Where Chrome and the specification text differ in grid track sizing, Chrome wins, and the code says so at each place: step 3.1 uses the minimum contribution also under a content constraint, base sizes are not capped by a `fit-content()` argument while space is distributed, and `auto`-minimum tracks with a `min-content` or `fit-content()` maximum do not grow for max-content contributions.

No Chrome fixture uses `grid-template-areas`; `tests/l7b_named_areas.rs` checks areas against hand-worked layouts, in LTR and RTL.

## For hosts

What a host reads besides the boxes, none of it stored per node or computed unless asked: `resolved_edges` and `content_box` (margin, border and padding in points on physical sides, percentages resolved); `layout_changes`, the nodes whose box changed since the list was cleared, once `track_layout_changes(true)` asked for it; `children_extent` and `has_overflow`. `insert_child` and `remove_child` change one child without handing the whole list over.

A host that installs a measure whose width does not depend on the height it is given (text) says so with `LayoutTree::set_measure_ignores_height`. The layout then answers "how wide at this height?" with the answer to "how wide?" for that leaf and for the plain rows and columns above it. `tests/r46_width_ignores_height.rs` covers the subtrees where the width does come from the height.

Incremental layout is checked against a layout from scratch on generated trees (`tests/r46_incremental_property.rs`). The same file checks that a layout with the cache equals one without it, and `tests/r46_work_counts.rs` pins how many nodes a first layout and a small change compute, so a cache that stops answering fails a test instead of only slowing down.

**Depends on:** no other workspace crate and no third-party crate.
