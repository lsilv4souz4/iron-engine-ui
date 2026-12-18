# iron-semantics

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (interpolation of rectangles and transforms).

Semantic and scene types shared by `iron-engine-core` and the platform crates: widget identity (`WidgetId`, `keyed`), `LayoutRect`, `Affine2` with its polygon clipping, `CaretAffinity`, the accessibility tree (`AccessibilityTree`, `AccessibleNode`, roles, actions, announcements) and the host text rasterizer contract (`ClusterRasterizer`).

They live below the platforms so a platform backend reads the tree without depending on the core. `iron-engine-core` re-exports every item at its old path and adds the parts that need the widget tree or the text shaper (`AccessibilityTreeBuild`, `AccessibleTextLayout`).
