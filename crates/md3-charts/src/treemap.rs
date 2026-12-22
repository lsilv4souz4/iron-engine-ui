#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Treemap: rectangles with area proportional to the value, by the
//! "squarified" algorithm (Bruls, Huizing and van Wijk, 2000), which keeps the
//! rectangles' aspect ratio close to 1. Hierarchy: the top-level nodes are the
//! groups (color and legend); the leaves are the navigable items. Non-positive
//! or non-finite values are left out of the drawing.

use std::sync::Arc;

use crate::memo::{at, Memo, SizeMemo};

use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::CanvasColor;
use md3_design::color::{Argb, Hct};

use crate::plot::{
    count_phrase, on_color, palette_color, pct, DataTable, DrawCtx, Md3Plot, Measure, PlotLabel,
    PlotScales, PlotSpec, TableValue, PALETTE_SIZE,
};

/// A node: leaf (no children) or group (value = sum of the children).
#[derive(Debug, Clone, PartialEq)]
pub struct TreemapNode {
    /// Name of the node.
    pub name: String,
    /// Value of the leaf; in groups, the sum of the children.
    pub value: f64,
    /// Children; empty in leaves.
    pub children: Vec<TreemapNode>,
}

impl TreemapNode {
    /// Leaf with a name and a value.
    pub fn leaf(name: impl Into<String>, value: f64) -> Self {
        Self {
            name: name.into(),
            value,
            children: Vec::new(),
        }
    }

    /// Group with a name whose value is the sum of the children.
    pub fn group(name: impl Into<String>, children: Vec<TreemapNode>) -> Self {
        Self {
            name: name.into(),
            value: 0.0,
            children,
        }
    }

    /// Effective value (sum of the positive leaves in groups).
    pub fn total(&self) -> f64 {
        if self.children.is_empty() {
            if self.value.is_finite() {
                self.value.max(0.0)
            } else {
                0.0
            }
        } else {
            self.children.iter().map(Self::total).sum()
        }
    }
}

/// A positioned leaf.
#[derive(Debug, Clone, PartialEq)]
struct Leaf {
    name: String,
    group: usize,
    /// Position among the leaves of the same group (tone variation).
    rank: usize,
    value: f64,
    /// The value over the largest leaf (0 to 1). Sums of these never
    /// overflow: leaves of 1e308 summed to infinity, and every area to 0.
    weight: f64,
}

/// The normalised total of each node, computed once (the
/// layout walked the tree for it at every level, and every item text walked
/// all of it).
#[derive(Debug, Clone, PartialEq, Default)]
struct Weight {
    total: f64,
    children: Vec<Weight>,
}

fn weigh(n: &TreemapNode, scale: f64) -> Weight {
    if n.children.is_empty() {
        Weight {
            total: n.total() * scale,
            children: Vec::new(),
        }
    } else {
        let children: Vec<Weight> = n.children.iter().map(|c| weigh(c, scale)).collect();
        Weight {
            total: children.iter().map(|c| c.total).sum(),
            children,
        }
    }
}

type ShadeMemo = (Option<(u32, bool)>, Vec<Option<Argb>>);

/// Treemap data.
#[derive(Debug, Clone)]
pub struct Treemap {
    nodes: Vec<TreemapNode>,
    leaves: Vec<Leaf>,
    weights: Vec<Weight>,
    /// Sum of the leaf weights.
    weight: f64,
    grouped: bool,
    /// Leaf tones per theme: (primary, dark) → color per (group, tone).
    shades: Memo<ShadeMemo>,
    /// Leaf rectangles per plot size, at the origin.
    layout: SizeMemo<Vec<LayoutRect>>,
}

impl PartialEq for Treemap {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes
    }
}

/// Treemap (ver [`Treemap`]).
pub type Md3Treemap = Md3Plot<Treemap>;

impl Treemap {
    /// Treemap from the first-level nodes.
    pub fn new(nodes: Vec<TreemapNode>) -> Self {
        let mut leaves = Vec::new();
        for (g, n) in nodes.iter().enumerate() {
            collect(n, g, &mut leaves);
        }
        let mut per_group = vec![0usize; nodes.len()];
        for l in &mut leaves {
            if let Some(k) = per_group.get_mut(l.group) {
                l.rank = *k;
                *k += 1;
            }
        }
        let grouped = nodes.iter().any(|n| !n.children.is_empty());
        let max = leaves.iter().map(|l| l.value).fold(0.0, f64::max);
        let scale = if max > 0.0 { 1.0 / max } else { 1.0 };
        for l in &mut leaves {
            l.weight = l.value * scale;
        }
        let weights: Vec<Weight> = nodes.iter().map(|n| weigh(n, scale)).collect();
        let weight = weights.iter().map(|w| w.total).sum();
        Self {
            nodes,
            leaves,
            weights,
            weight,
            grouped,
            shades: Memo::new((None, Vec::new())),
            layout: SizeMemo::default(),
        }
    }

    /// Leaves only, no groups.
    pub fn from_values(items: Vec<(String, f64)>) -> Self {
        Self::new(
            items
                .into_iter()
                .map(|(n, v)| TreemapNode::leaf(n, v))
                .collect(),
        )
    }

    /// The first-level nodes.
    pub fn nodes(&self) -> &[TreemapNode] {
        &self.nodes
    }

    fn total(&self) -> f64 {
        self.nodes.iter().map(TreemapNode::total).sum()
    }

    /// Share (%) of leaf `l` in the whole.
    fn share(&self, l: &Leaf) -> f64 {
        if self.weight > 0.0 {
            l.weight / self.weight * 100.0
        } else {
            0.0
        }
    }

    fn grouped(&self) -> bool {
        self.grouped
    }

    /// Leaf rectangles (in the order of `leaves`) for a plot of `plot`'s
    /// size, at the origin: [`at`] moves one to `plot`.
    fn rects(&self, plot: LayoutRect) -> Arc<Vec<LayoutRect>> {
        self.layout.get(plot.width, plot.height, || {
            let mut out = vec![LayoutRect::default(); self.leaves.len()];
            let mut next = 0usize;
            let area = Area {
                x: 0.0,
                y: 0.0,
                w: f64::from(plot.width.max(0.0)),
                h: f64::from(plot.height.max(0.0)),
            };
            layout_level(&self.nodes, &self.weights, area, &mut next, &mut out, 0);
            out
        })
    }

    /// Rectangle of leaf `i` in `plot` (`None` when it is not an item).
    fn rect(&self, plot: LayoutRect, i: usize) -> Option<LayoutRect> {
        if !self.has_item(i, 0) {
            return None;
        }
        self.rects(plot).get(i).map(|r| at(plot, *r))
    }

    fn leaf_color(&self, theme: &ThemeManager, i: usize) -> Argb {
        let Some(l) = self.leaves.get(i) else {
            return palette_color(theme, 0);
        };
        if !self.grouped() {
            return palette_color(theme, i);
        }
        // Leaves of the same group: same colour with a slightly varied tone (five
        // variations per palette colour, resolved once per theme).
        let slot = (l.group % PALETTE_SIZE) * 5 + l.rank % 5;
        let s = theme.scheme();
        let key = (s.primary.0, s.is_dark);
        let mut memo = self.shades.lock();
        if memo.0 != Some(key) {
            *memo = (Some(key), vec![None; PALETTE_SIZE * 5]);
        }
        if let Some(Some(c)) = memo.1.get(slot) {
            return *c;
        }
        let base = Hct::from_argb(palette_color(theme, l.group));
        let shift = [0.0, 6.0, -6.0, 12.0, -12.0][l.rank % 5];
        let c = Hct::from_hct(
            base.hue(),
            base.chroma(),
            (base.tone() + shift).clamp(5.0, 95.0),
        )
        .argb();
        if let Some(m) = memo.1.get_mut(slot) {
            *m = Some(c);
        }
        c
    }
}

fn collect(n: &TreemapNode, group: usize, out: &mut Vec<Leaf>) {
    if n.children.is_empty() {
        out.push(Leaf {
            name: n.name.clone(),
            group,
            rank: 0,
            value: n.total(),
            weight: 0.0,
        });
    } else {
        for c in &n.children {
            collect(c, group, out);
        }
    }
}

/// A rectangle in f64 for the layout (f32 accumulation made 33
/// of 100k leaves overshoot the plot).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Area {
    fn rect(self) -> LayoutRect {
        LayoutRect::new(self.x as f32, self.y as f32, self.w as f32, self.h as f32)
    }
}

impl From<LayoutRect> for Area {
    fn from(r: LayoutRect) -> Self {
        Self {
            x: f64::from(r.x),
            y: f64::from(r.y),
            w: f64::from(r.width),
            h: f64::from(r.height),
        }
    }
}

/// Distributes `nodes` (with their `weights`) in `rect`; the leaves get
/// indices in the order of [`collect`] (depth first) starting from `*next`.
fn layout_level(
    nodes: &[TreemapNode],
    weights: &[Weight],
    rect: Area,
    next: &mut usize,
    out: &mut [LayoutRect],
    depth: usize,
) {
    // First leaf index of each node (original order).
    let mut firsts = Vec::with_capacity(nodes.len());
    let first = *next;
    let mut k = first;
    for n in nodes {
        firsts.push(k);
        k += leaf_count(n);
    }
    *next = k;
    let total: f64 = weights.iter().map(|w| w.total).sum();
    if total <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
        // A group with no room left (its inset rectangle
        // collapsed) puts its leaves at a point of its own place, inside the
        // plot; they kept a rectangle at the window's origin.
        let point = LayoutRect::new(rect.x as f32, rect.y as f32, 0.0, 0.0);
        for slot in out.iter_mut().take(k).skip(first) {
            *slot = point;
        }
        return;
    }
    let scale = rect.w * rect.h / total;
    let mut items: Vec<(usize, f64)> = weights
        .iter()
        .enumerate()
        .map(|(i, w)| (i, w.total * scale))
        .filter(|(_, a)| *a > 0.0)
        .collect();
    items.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (i, r) in squarify(&items, rect) {
        let (Some(n), Some(w), Some(&f)) = (nodes.get(i), weights.get(i), firsts.get(i)) else {
            continue;
        };
        if n.children.is_empty() {
            if let Some(slot) = out.get_mut(f) {
                *slot = r.rect();
            }
        } else {
            // Groups: 2 dp of breathing room between them at the first level.
            let inset: f64 = if depth == 0 { 1.0 } else { 0.0 };
            // The inset never moves past the group's middle,
            // so a collapsed group stays inside its own rectangle.
            let (dx, dy) = (inset.min(r.w * 0.5), inset.min(r.h * 0.5));
            let inner = Area {
                x: r.x + dx,
                y: r.y + dy,
                w: r.w - 2.0 * dx,
                h: r.h - 2.0 * dy,
            };
            let mut sub = f;
            layout_level(&n.children, &w.children, inner, &mut sub, out, depth + 1);
        }
    }
}

fn leaf_count(n: &TreemapNode) -> usize {
    if n.children.is_empty() {
        1
    } else {
        n.children.iter().map(leaf_count).sum()
    }
}

/// Worst aspect ratio of a row of areas `row` along a side `w`.
fn worst(sum: f64, min: f64, max: f64, w: f64) -> f64 {
    if sum <= 0.0 || min <= 0.0 {
        return f64::INFINITY;
    }
    let (w2, s2) = (w * w, sum * sum);
    (w2 * max / s2).max(s2 / (w2 * min))
}

/// Squarified: `items` = (index, area) in descending area order, with
/// sum equal to the area of `rect`. Returns the rectangle of each index.
pub(crate) fn squarify(items: &[(usize, f64)], rect: Area) -> Vec<(usize, Area)> {
    let mut out = Vec::with_capacity(items.len());
    let mut rect = rect;
    let mut start = 0;
    while start < items.len() {
        let side = rect.w.min(rect.h);
        let mut end = start + 1;
        let (mut sum, mut min, mut max) = (items[start].1, items[start].1, items[start].1);
        while end < items.len() {
            let a = items[end].1;
            let before = worst(sum, min, max, side);
            let after = worst(sum + a, min.min(a), max.max(a), side);
            if after > before {
                break;
            }
            sum += a;
            min = min.min(a);
            max = max.max(a);
            end += 1;
        }
        let last = end == items.len();
        rect = lay_row(&items[start..end], sum, rect, last, &mut out);
        start = end;
    }
    out
}

/// Places the row along the shorter side of `rect`; returns what is left.
///
/// In f64, the last item of the row ends at the row's end and
/// the last row takes all that is left, so rounding never runs past the
/// rectangle.
fn lay_row(
    row: &[(usize, f64)],
    sum: f64,
    rect: Area,
    last_row: bool,
    out: &mut Vec<(usize, Area)>,
) -> Area {
    let thick = |side: f64, across: f64| {
        if last_row {
            across
        } else if side > 0.0 {
            (sum / side).min(across)
        } else {
            0.0
        }
    };
    let n = row.len();
    if rect.w >= rect.h {
        // Column on the left.
        let w = thick(rect.h, rect.w);
        let mut y = rect.y;
        for (k, (i, a)) in row.iter().enumerate() {
            let h = if k + 1 == n {
                rect.y + rect.h - y
            } else if w > 0.0 {
                *a / w
            } else {
                0.0
            };
            let h = h.clamp(0.0, (rect.y + rect.h - y).max(0.0));
            out.push((*i, Area { x: rect.x, y, w, h }));
            y += h;
        }
        Area {
            x: rect.x + w,
            y: rect.y,
            w: (rect.w - w).max(0.0),
            h: rect.h,
        }
    } else {
        // Row on top.
        let h = thick(rect.w, rect.h);
        let mut x = rect.x;
        for (k, (i, a)) in row.iter().enumerate() {
            let w = if k + 1 == n {
                rect.x + rect.w - x
            } else if h > 0.0 {
                *a / h
            } else {
                0.0
            };
            let w = w.clamp(0.0, (rect.x + rect.w - x).max(0.0));
            out.push((*i, Area { x, y: rect.y, w, h }));
            x += w;
        }
        Area {
            x: rect.x,
            y: rect.y + h,
            w: rect.w,
            h: (rect.h - h).max(0.0),
        }
    }
}

impl Md3Plot<Treemap> {
    /// Treemap from the first-level nodes.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn treemap(nodes: Vec<TreemapNode>) -> Self {
        Self::new(Treemap::new(nodes))
    }
}

/// Rectangle with 0.5 dp of breathing room on each side.
///
/// Never past the middle, so a leaf thinner than 1 dp keeps
/// its highlight inside its rectangle (it moved 0.5 dp past the plot).
fn inset(r: LayoutRect) -> LayoutRect {
    let (dx, dy) = ((r.width * 0.5).min(0.5), (r.height * 0.5).min(0.5));
    LayoutRect::new(r.x + dx, r.y + dy, r.width - 2.0 * dx, r.height - 2.0 * dy)
}

impl Treemap {
    /// The data table with the headers in `strings`.
    fn table_for(&self, strings: &UiStrings) -> DataTable {
        DataTable {
            headers: vec![
                strings.plot_item.into(),
                strings.plot_group.into(),
                strings.chart_value.into(),
                "%".into(),
            ],
            rows: self
                .leaves
                .iter()
                .map(|l| {
                    (
                        l.name.clone(),
                        vec![
                            TableValue::Text(
                                self.nodes
                                    .get(l.group)
                                    .map(|n| n.name.clone())
                                    .unwrap_or_default(),
                            ),
                            TableValue::Num(l.value),
                            TableValue::Num(self.share(l)),
                        ],
                    )
                })
                .collect(),
        }
    }
}

impl PlotSpec for Treemap {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.treemap_name
    }

    fn dims(&self) -> (usize, usize) {
        (self.leaves.len(), 1)
    }

    /// A zero, negative or non-finite leaf is not drawn, so it
    /// is no item (its anchor was the window's origin).
    fn has_item(&self, r: usize, c: usize) -> bool {
        c == 0 && self.leaves.get(r).is_some_and(|l| l.weight > 0.0)
    }

    fn column_count(&self) -> Option<usize> {
        Some(4)
    }

    fn legend(&self) -> Vec<String> {
        if self.grouped() {
            self.nodes.iter().map(|n| n.name.clone()).collect()
        } else {
            Vec::new()
        }
    }

    fn table(&self) -> DataTable {
        self.table_for(UiStrings::of(Locale::default()))
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        self.table_for(strings)
    }

    fn item_cell(&self, _r: usize, _c: usize) -> usize {
        1
    }

    fn item_text(&self, r: usize, _c: usize, fmt: &NumberFormat) -> String {
        let Some(l) = self.leaves.get(r) else {
            return String::new();
        };
        let share = self.share(l);
        let group = match self.nodes.get(l.group) {
            Some(g) if !g.children.is_empty() => format!("{} › ", g.name),
            _ => String::new(),
        };
        format!(
            "{group}{}: {} ({} %)",
            l.name,
            fmt.format(l.value),
            pct(fmt, share)
        )
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let groups = if self.grouped() {
            count_phrase(
                strings,
                self.nodes.len(),
                strings.treemap_in_groups_one,
                strings.treemap_in_groups,
            )
        } else {
            String::new()
        };
        // In the singular for one item.
        let summary = if self.leaves.len() == 1 {
            strings.treemap_summary_one
        } else {
            strings.treemap_summary
        };
        let mut out = fill(
            summary,
            &[
                &self.leaves.len().to_string(),
                &groups,
                &fmt.format(self.total()),
            ],
        );
        let mut order: Vec<usize> = (0..self.leaves.len()).collect();
        order.sort_by(|a, b| self.leaves[*b].value.total_cmp(&self.leaves[*a].value));
        let top: Vec<String> = order
            .iter()
            .take(3)
            .map(|i| self.item_text(*i, 0, fmt))
            .collect();
        if !top.is_empty() {
            out.push_str(&fill(strings.treemap_largest, &[&top.join("; ")]));
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let p = cx.progress.clamp(0.0, 1.0);
        let plot = cx.scales.plot;
        let rects = self.rects(plot);
        for (i, r) in rects.iter().enumerate() {
            let r = inset(at(plot, *r));
            if r.width <= 0.0 || r.height <= 0.0 {
                continue;
            }
            // Draw: each rectangle grows from its own center.
            let (w, h) = (r.width * p, r.height * p);
            let g = LayoutRect::new(r.x + (r.width - w) * 0.5, r.y + (r.height - h) * 0.5, w, h);
            cx.canvas
                .fill_rect(g, CanvasColor::from_argb(self.leaf_color(cx.theme, i).0));
        }
        self.leaves.len()
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let rect = self.rect(sc.plot, r)?;
        Some((rect.x + rect.width * 0.5, rect.y + rect.height * 0.5))
    }

    fn hit(&self, sc: &PlotScales, x: f32, y: f32) -> Option<(usize, usize)> {
        // In the layout's coordinates (at the origin), so no rectangle moves.
        let (x, y) = (x - sc.plot.x, y - sc.plot.y);
        let rects = self.rects(sc.plot);
        // Only items have an area, so the first search needs no filter.
        rects
            .iter()
            .position(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
            // A leaf left with no area (a collapsed group) is hit at its point.
            .or_else(|| {
                rects.iter().enumerate().position(|(i, r)| {
                    self.has_item(i, 0)
                        && x >= r.x
                        && x <= r.x + r.width
                        && y >= r.y
                        && y <= r.y + r.height
                })
            })
            .map(|i| (i, 0))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        self.rect(sc.plot, r).map(|r| (inset(r), 0.0))
    }

    fn item_color(&self, theme: &ThemeManager, r: usize, _c: usize) -> Argb {
        on_color(self.leaf_color(theme, r))
    }

    fn labels(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        _fmt: &NumberFormat,
        measure: Measure<'_>,
    ) -> Vec<PlotLabel> {
        let rects = self.rects(sc.plot);
        let mut out = Vec::new();
        for (i, (l, r)) in self.leaves.iter().zip(rects.iter()).enumerate() {
            let r = at(sc.plot, *r);
            if r.height < 18.0 || measure(&l.name, TypeRole::LabelSmall) + 10.0 > r.width {
                continue;
            }
            out.push(
                PlotLabel::new(l.name.clone(), r.x + 6.0, r.y + 10.0)
                    .align(crate::plot::LabelAlign::Start)
                    .color(on_color(self.leaf_color(theme, i))),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squarify_covers_the_rect_without_overlap() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let values = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let total: f64 = values.iter().sum();
        let k = 600.0 * 400.0 / total;
        let items: Vec<(usize, f64)> = values.iter().map(|v| v * k).enumerate().collect();
        let out: Vec<(usize, LayoutRect)> = squarify(&items, Area::from(rect))
            .into_iter()
            .map(|(i, a)| (i, a.rect()))
            .collect();
        assert_eq!(out.len(), values.len());
        let area: f32 = out.iter().map(|(_, r)| r.width * r.height).sum();
        assert!((area - 240_000.0).abs() < 1.0, "area {area}");
        for (i, (_, a)) in out.iter().enumerate() {
            for (_, b) in &out[i + 1..] {
                let ox = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                let oy = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
                assert!(ox <= 0.01 || oy <= 0.01, "overlap");
            }
            assert!(a.x >= -0.01 && a.x + a.width <= 600.01);
            assert!(a.y >= -0.01 && a.y + a.height <= 400.01);
        }
        // Reasonable proportions (the algorithm avoids thin strips).
        for (_, r) in &out {
            let ratio = r.width.max(r.height) / r.width.min(r.height).max(1e-3);
            assert!(ratio < 4.0, "ratio {ratio}");
        }
    }

    #[test]
    fn groups_place_leaves_inside_their_group() {
        let t = Treemap::new(vec![
            TreemapNode::group(
                "A",
                vec![TreemapNode::leaf("a1", 5.0), TreemapNode::leaf("a2", 3.0)],
            ),
            TreemapNode::leaf("b", 8.0),
            TreemapNode::leaf("zero", 0.0),
        ]);
        let rects = t.rects(LayoutRect::new(0.0, 0.0, 400.0, 200.0));
        assert_eq!(rects.len(), 4);
        let area = |r: &LayoutRect| r.width * r.height;
        assert!((area(&rects[0]) / area(&rects[1]) - 5.0 / 3.0).abs() < 0.05);
        assert_eq!(area(&rects[3]), 0.0);
    }

    /// Accumulating in f32 in `lay_row` put 33 of 100k leaf
    /// rectangles past the plot by more than 0.01 dp.
    #[test]
    fn no_leaf_rectangle_overshoots_the_plot() {
        let n = 100_000;
        let t = Treemap::from_values(
            (0..n)
                .map(|i| (format!("t{i}"), ((i * 7919) % 1000) as f64 + 1.0))
                .collect(),
        );
        let plot = LayoutRect::new(0.0, 0.0, 1184.0, 752.0);
        let over = t
            .rects(plot)
            .iter()
            .filter(|r| {
                r.x < -0.01
                    || r.y < -0.01
                    || r.x + r.width > plot.width + 0.01
                    || r.y + r.height > plot.height + 0.01
            })
            .count();
        assert_eq!(over, 0);
    }

    /// The raster draws in local coordinates and the hit test,
    /// anchors and labels in screen ones; the layout memo was keyed by the
    /// rectangle, so they took turns recomputing it. Keyed by the size, one
    /// layout serves both, and the screen rectangles are the local ones moved.
    #[test]
    fn local_and_screen_rectangles_share_one_layout() {
        let t = Treemap::from_values((0..50).map(|i| (format!("t{i}"), i as f64 + 1.0)).collect());
        let local = LayoutRect::new(0.0, 0.0, 400.0, 200.0);
        let screen = LayoutRect::new(31.0, 17.0, 400.0, 200.0);
        let a = t.rects(local);
        for _ in 0..3 {
            let _ = t.rects(screen);
            let _ = t.rects(local);
        }
        assert_eq!(t.layout.builds(), 1);
        let r = t.rect(screen, 7);
        assert_eq!(r, a.get(7).map(|r| at(screen, *r)));
        let _ = t.rects(LayoutRect::new(0.0, 0.0, 300.0, 200.0));
        assert_eq!(t.layout.builds(), 2, "a new size lays out again");
    }
}
