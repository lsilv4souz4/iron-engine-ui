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
| Benchmarks | Benchmark against Taffy (`benches/vs_taffy.rs`, Taffy as a dev dependency only), and the optimizations it led to: buffers reused across the grid sizing steps, a single-track path for the usual grid item, one block-axis measure per item, no style copies per item or per cache lookup, rounding and clean-up that visit only what changed |
| Integration | `iron-engine-core`'s `LayoutEngine` lays out with iron-layout and its public layout types are this crate's (`NodeId`, `LayoutError`, `Style` as `LayoutStyle`); Taffy is out of every product dependency. |
| Application API | Yoga functions for app creators: new `FlexDivStyle` fields and shortcuts, logical sides, text baseline, RTL rows mirrored by default, full layout in declarative screens (JSON and TOML), and the C, Python and JS/Node bindings with their `.d.ts` |

## Tests

The `tests/yoga_*.rs` files are Yoga's layout tests (generated in Chrome), ported by `tools/port-yoga-tests.mjs`. See `tests/NOTICE-yoga.md`. All 1,056 ported cases (LTR and RTL) pass. The 10 size-keyword cases (`max-content`, `stretch`) and the 16 that need `display: contents` pass too.

The `tests/chrome_grid_*.rs` files are Taffy's grid fixtures laid out by the local Chrome, ported by `tools/port-chrome-tests.mjs`. See `tests/NOTICE-taffy.md`. Each fixture gives four tests (border-box and content-box, LTR and RTL). All 2,032 active tests pass. Grid baselines, `safe` alignment, subgrid and the size keywords (`min-content`, `max-content`, `fit-content`, `stretch`) are supported. Of the ignored ones, 172 are **refused by design** and say so in their ignore message: 100 need more than 1,000 grid lines (`MAX_TRACKS`), 48 a `scrollbar-gutter` (Iron's scroll bars are overlays), 16 block layout and 8 vertical writing modes. 4 wait for a baseline-shim detail and 4 are a fixture Taffy disables upstream, whose Chrome result we do not follow.

Where Chrome and the specification text differ in grid track sizing, Chrome wins, and the code says so at each place: step 3.1 uses the minimum contribution also under a content constraint, base sizes are not capped by a `fit-content()` argument while space is distributed, and `auto`-minimum tracks with a `min-content` or `fit-content()` maximum do not grow for max-content contributions.

No Chrome fixture uses `grid-template-areas`; `tests/l7b_named_areas.rs` checks areas against hand-worked layouts, in LTR and RTL.

## Performance

Two benchmarks lay out the same trees in every engine (release build, median of 101 runs with the engines taking turns, root width fixed in all):

- `cargo bench -p iron-layout --bench vs_taffy`: against Taffy, a dev dependency only.
- `benches/vs_yoga/`: against Taffy and Yoga, and what each allocates. A standalone package, because Yoga is C++ and is compiled from its source; see its `README.md`.

Both print the times, what building each tree costs without any layout, and, for every scenario, how many nodes each other engine places more than one point away from iron-layout's (one point is what two ways of rounding differ by). Measured with `benches/vs_yoga` (Windows 11, rustc 1.99, MSVC 14.44; Taffy 0.15.1, Yoga 3.2.2), all three engines in the same run:

| Scenario | Nodes | iron-layout | Taffy 0.15 | Yoga 3.2 | Iron / Taffy | Iron / Yoga |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Flex, 10k boxes, first layout | 10,211 | 1.84 ms | 2.74 ms | 7.97 ms | 0.67 | 0.23 |
| Flex, 2k measured texts, first layout | 2,045 | 0.59 ms | 1.39 ms | 2.75 ms | 0.42 | 0.21 |
| Flex, 10k boxes, one box changes | 10,211 | 0.018 ms | 0.324 ms | 0.498 ms | 0.05 | 0.04 |
| Flex, 10k boxes, nothing changes | 10,211 | 0.000 ms | 0.296 ms | 0.001 ms | 0.00 | — |
| Flex, 10k boxes, window resized | 10,211 | 1.73 ms | 2.37 ms | 7.88 ms | 0.73 | 0.22 |
| Flex, 2k measured texts, window resized | 2,045 | 0.57 ms | 1.08 ms | 2.94 ms | 0.52 | 0.19 |
| Flex, 3k nested widgets, first layout | 3,280 | 2.90 ms | 12.39 ms | 36.19 ms* | 0.23 | 0.08* |
| Flex, 3k nested widgets, one leaf changes | 3,280 | 0.268 ms | 1.937 ms | 3.473 ms* | 0.14 | 0.08* |
| Flex, 3k nested widgets, window resized | 3,280 | 0.003 ms | 0.106 ms | 39.02 ms* | 0.02 | 0.00* |
| Flex, list of 2k rows, first layout | 12,001 | 5.53 ms | 10.78 ms | 14.86 ms* | 0.51 | 0.37* |
| Flex, list of 2k rows, window resized | 12,001 | 4.71 ms | 7.53 ms | 16.90 ms* | 0.63 | 0.28* |
| Flex, chain 100 deep, first layout | 101 | 0.086 ms | 14.857 ms | 0.464 ms | 0.01 | 0.19 |
| Grid of `1fr` columns, 2k texts, first layout | 2,001 | 0.64 ms | 0.98 ms | — | 0.65 | — |
| Grid of `auto` columns, 2k texts, first layout | 2,001 | 0.65 ms | 1.08 ms | — | 0.60 | — |
| Grid of `auto` columns, 2k texts, one text changes | 2,001 | 0.38 ms | 0.67 ms | — | 0.57 | — |
| Grid of `auto` columns, 2k texts, window resized | 2,001 | 0.48 ms | 0.87 ms | — | 0.55 | — |

\* Yoga does not lay out the same thing there: see below.

Building the tree (creating and linking the nodes, no layout):

| Tree | Nodes | iron-layout | Taffy 0.15 | Yoga 3.2 |
| --- | ---: | ---: | ---: | ---: |
| Flex, 10k boxes | 10,211 | 1.15 ms | 7.86 ms | 1.17 ms |
| Flex, 2k measured texts | 2,045 | 0.19 ms | 0.98 ms | 0.17 ms |
| Flex, 3k nested widgets | 3,280 | 0.43 ms | 1.96 ms | 0.39 ms |
| Flex, list of 2k rows | 12,001 | 1.29 ms | 8.55 ms | 1.65 ms |
| Grid, 2k texts | 2,001 | 0.19 ms | 0.97 ms | — |

Do the engines agree on the layout?

- **Taffy:** no node more than one point away from iron-layout's in any of the 16 scenarios.
- **Yoga:** the same on the boxes, the texts and the chain. On the nested widgets and the list it places most nodes elsewhere (3,273 of 3,280; 8,997 of 12,001), so its times there are for another layout. Yoga has no automatic minimum size and no min-content sizing, which is the likely reason; the cause was not traced. It has no grid.

Memory kept after the first layout, in bytes per node (every allocation counted, Yoga's included):

| Tree | Nodes | iron-layout | Taffy 0.15 | Yoga 3.2 |
| --- | ---: | ---: | ---: | ---: |
| Flex, 10k boxes | 10,211 | 470 | 2,162 | 598 |
| Flex, 10k boxes, every style different | 10,201 | 598 | 2,164 | 599 |
| Flex, 2k measured texts | 2,045 | 480 | 1,434 | 617 |
| Flex, 3k nested widgets | 3,280 | 478 | 1,710 | 604 |
| Flex, list of 2k rows | 12,001 | 496 | 1,868 | 603 |
| Grid, 2k texts | 2,001 | 491 | 1,474 | — |
| Flex, chain 100 deep | 101 | 904 | 1,724 | 595 |

iron-layout is the fastest to lay out in every scenario, builds a tree about as fast as Yoga and seven times as fast as Taffy, and keeps less memory than Yoga on large trees and a quarter of Taffy's. A layout after a small change, or after none, costs a fraction of the others', because only the changed branch is laid out and rounded again.

What the tables do not say:

- A node's style is kept in two halves, each shared with the nodes that have an equal one: the edges and the grid placement, which screens repeat a lot, and the rest. A tree where every node has its own size still shares the edges, and keeps what Yoga keeps (598 bytes per node).
- A small or deep tree pays for the engine's reused vectors, about 280 bytes per nesting level: the chain of 101 nodes keeps 904 bytes per node, a list of 21 nodes 18 KB where Yoga keeps 13.

The nested scenario (containers of three children, seven levels deep, boxes and texts at the leaves) is the shape of a widget screen. Its layout was checked against Chrome 156 node by node (`tests/r46_chrome_nested.rs`).

What a host reads besides the boxes, none of it stored per node or computed unless asked: `resolved_edges` and `content_box` (margin, border and padding in points on physical sides, percentages resolved); `layout_changes`, the nodes whose box changed since the list was cleared, once `track_layout_changes(true)` asked for it; `children_extent` and `has_overflow`. `insert_child` and `remove_child` change one child without handing the whole list over.

A host that installs a measure whose width does not depend on the height it is given (text) says so with `LayoutTree::set_measure_ignores_height`. The layout then answers "how wide at this height?" with the answer to "how wide?" for that leaf and for the plain rows and columns above it: a third less work on a first layout of nested containers. `tests/r46_width_ignores_height.rs` covers the subtrees where the width does come from the height.

Incremental layout is checked against a layout from scratch on generated trees (`tests/r46_incremental_property.rs`). The same file checks that a layout with the cache equals one without it, and `tests/r46_work_counts.rs` pins how many nodes a first layout and a small change compute, so a cache that stops answering fails a test instead of only slowing down.

**Depends on:** no other workspace crate and no third-party crate.
