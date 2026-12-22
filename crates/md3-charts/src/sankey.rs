#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Sankey: nodes in columns and links with thickness proportional to the
//! flow. Own layout (no third-party crates), in the spirit of d3-sankey:
//!
//! 1. **Columns**: depth by the longest path from the sources
//!    (Kahn's topological order); nodes with no outflow go to the last column.
//!    Links that would close a cycle and self-links are ignored (they stay
//!    in the data table, marked as "ignorada").
//! 2. **Height**: node value = max(inflow, outflow); a common `ky` scale
//!    (that of the fullest column) converts value to dp.
//! 3. **Vertical position**: stacks each column and runs 8 relaxation passes
//!    (each node moves to the weighted center of its neighbors, alternating
//!    left→right and right→left) with collision resolution.
//! 4. **Links**: outflows ordered by the y of the target and inflows by the y of the
//!    source, stacked inside the node; the band follows `y0 + (y1 − y0)·s(u)`
//!    with `s(u) = 3u² − 2u³`, used the same in drawing and hit testing.

use std::sync::Arc;

use crate::memo::{at, SizeMemo};

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{CanvasColor, Path2D};

use crate::plot::{
    count_phrase, palette_color, DataTable, DrawCtx, LabelAlign, Md3Plot, Measure, PlotLabel,
    PlotScales, PlotSpec, TableValue,
};

const RELAX_PASSES: usize = 8;
const CURVE_STEPS: usize = 24;

/// A link `from → to` with `value`.
#[derive(Debug, Clone, PartialEq)]
pub struct SankeyLink {
    /// Index of the source node.
    pub from: usize,
    /// Index of the target node.
    pub to: usize,
    /// Flow carried by the link.
    pub value: f64,
}

impl SankeyLink {
    /// Link from node `from` to node `to` with flow `value`.
    pub fn new(from: usize, to: usize, value: f64) -> Self {
        Self { from, to, value }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Layout {
    nodes: Vec<LayoutRect>,
    /// Per link: (x0, y0 top at the source, x1, y1 top at the target,
    /// thickness); `None` = ignored.
    links: Vec<Option<LinkGeo>>,
}

/// (x0, y0, x1, y1, thickness) of a link.
type LinkGeo = (f32, f32, f32, f32, f32);

/// Sankey data.
#[derive(Debug, Clone)]
pub struct Sankey {
    nodes: Vec<String>,
    links: Vec<SankeyLink>,
    /// Accepted links (no cycle, value > 0, valid indices).
    valid: Vec<bool>,
    column: Vec<usize>,
    /// (inflow, outflow) of each node, only with the accepted links.
    flow: Vec<(f64, f64)>,
    /// The layout per plot size, at the origin.
    layout: SizeMemo<Layout>,
    /// The same layout mirrored (right to left).
    mirrored: SizeMemo<Layout>,
}

impl PartialEq for Sankey {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes && self.links == other.links
    }
}

/// Sankey (ver [`Sankey`]).
pub type Md3Sankey = Md3Plot<Sankey>;

impl Sankey {
    /// Sankey diagram from the node names and the links.
    pub fn new(nodes: Vec<String>, links: Vec<SankeyLink>) -> Self {
        let n = nodes.len();
        let usable = |l: &SankeyLink| {
            l.from < n && l.to < n && l.from != l.to && l.value.is_finite() && l.value > 0.0
        };
        // Accepts links in the given order if they do not close a cycle.
        //
        // A cycle lies inside one strongly connected component
        // of the usable links, so a link between two components never closes
        // one, and a link inside a component can only close one through it.
        // The components come from one linear pass (Tarjan); only links
        // inside a cycle search, only that component, with one reused
        // visited stamp. The accepted links are the same as before: a search
        // over the whole graph built so far and a new visited vector per link
        // took ~160 ms for a chain of 8000 links given tail first.
        let mut all: Vec<Vec<usize>> = vec![Vec::new(); n];
        for l in links.iter().filter(|l| usable(l)) {
            all[l.from].push(l.to);
        }
        let comp = components(&all);
        let mut valid = vec![false; links.len()];
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut seen = vec![0u32; n];
        let mut stamp = 0u32;
        let mut stack = Vec::new();
        for (k, l) in links.iter().enumerate() {
            if !usable(l) {
                continue;
            }
            let inside = comp[l.from] == comp[l.to];
            let ok = !inside || {
                stamp = stamp.wrapping_add(1);
                if stamp == 0 {
                    seen.fill(0);
                    stamp = 1;
                }
                !reaches(&adj, &comp, l.to, l.from, &mut seen, stamp, &mut stack)
            };
            if ok {
                adj[l.from].push(l.to);
                valid[k] = true;
            }
        }
        // Depth by longest path (Kahn).
        let mut indeg = vec![0usize; n];
        for v in adj.iter().flatten() {
            indeg[*v] += 1;
        }
        let mut depth = vec![0usize; n];
        let mut queue: Vec<usize> = (0..n).filter(|i| indeg[*i] == 0).collect();
        let mut head = 0;
        while head < queue.len() {
            let u = queue[head];
            head += 1;
            for &v in &adj[u] {
                depth[v] = depth[v].max(depth[u] + 1);
                indeg[v] -= 1;
                if indeg[v] == 0 {
                    queue.push(v);
                }
            }
        }
        let max_depth = depth.iter().copied().max().unwrap_or(0);
        let mut has_in = vec![false; n];
        for v in adj.iter().flatten() {
            has_in[*v] = true;
        }
        for (i, d) in depth.iter_mut().enumerate() {
            if adj[i].is_empty() && has_in[i] {
                *d = max_depth;
            }
        }
        let mut flow = vec![(0.0, 0.0); n];
        for (k, l) in links.iter().enumerate() {
            if valid[k] {
                flow[l.to].0 += l.value;
                flow[l.from].1 += l.value;
            }
        }
        Self {
            nodes,
            links,
            valid,
            column: depth,
            flow,
            layout: SizeMemo::default(),
            mirrored: SizeMemo::default(),
        }
    }

    /// Node names.
    pub fn nodes(&self) -> &[String] {
        &self.nodes
    }

    /// The links.
    pub fn links(&self) -> &[SankeyLink] {
        &self.links
    }

    /// Link `k` made it into the drawing.
    pub fn is_link_drawn(&self, k: usize) -> bool {
        self.valid.get(k).copied().unwrap_or(false)
    }

    fn flows(&self, i: usize) -> (f64, f64) {
        self.flow.get(i).copied().unwrap_or((0.0, 0.0))
    }

    fn node_value(&self, i: usize) -> f64 {
        let (a, b) = self.flows(i);
        a.max(b)
    }

    /// The layout for a plot of `plot`'s size, at the origin: [`at`] and
    /// [`moved`] place its pieces in `plot`.
    fn layout(&self, sc: &PlotScales) -> Arc<Layout> {
        let plot = sc.plot;
        let local = LayoutRect::new(0.0, 0.0, plot.width, plot.height);
        // The theme's node sizes shape the layout: they are part of its key.
        let key = [sc.chart.sankey_node, sc.chart.sankey_node_gap];
        if sc.mirror {
            // Right to left the flow runs from the right: the
            // sources are on the right. Each link keeps its source first, so
            // it grows from the source in the entry.
            return self.mirrored.get_with(plot.width, plot.height, key, || {
                let mut lay = self.compute(local, sc.chart);
                let w = plot.width;
                for n in &mut lay.nodes {
                    n.x = w - n.x - n.width;
                }
                for lk in lay.links.iter_mut().flatten() {
                    lk.0 = w - lk.0;
                    lk.2 = w - lk.2;
                }
                lay
            });
        }
        self.layout.get_with(plot.width, plot.height, key, || {
            self.compute(local, sc.chart)
        })
    }

    fn compute(&self, plot: LayoutRect, chart: md3_design::ChartMetrics) -> Layout {
        let n = self.nodes.len();
        let cols = self.column.iter().copied().max().map_or(0, |m| m + 1);
        let mut out = Layout {
            nodes: vec![LayoutRect::default(); n],
            links: vec![None; self.links.len()],
        };
        if n == 0 || cols == 0 {
            return out;
        }
        let mut by_col: Vec<Vec<usize>> = vec![Vec::new(); cols];
        for i in 0..n {
            by_col[self.column[i]].push(i);
        }
        // Flows over the largest link (0 to 1): no sum overflows, whatever
        // the values (links of 1e308 made every height NaN).
        let top = self
            .links
            .iter()
            .zip(&self.valid)
            .filter(|(_, v)| **v)
            .map(|(l, _)| l.value)
            .fold(0.0, f64::max);
        let unit = if top > 0.0 { 1.0 / top } else { 1.0 };
        let link_v = |l: &SankeyLink| l.value * unit;
        let mut flow = vec![(0.0f64, 0.0f64); n];
        for (l, _) in self.links.iter().zip(&self.valid).filter(|(_, v)| **v) {
            flow[l.to].0 += link_v(l);
            flow[l.from].1 += link_v(l);
        }
        let values: Vec<f64> = flow.iter().map(|(a, b)| a.max(*b)).collect();
        // As in d3-sankey, the gap shrinks when the fullest
        // column would not fit with it, and so does the minimum height; the
        // common scale `ky` leaves room for the minimum heights when they
        // are needed. With a fixed 10 dp gap, 60 nodes in a column went up
        // to y = -330.
        let longest = by_col.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let min_h = (plot.height / longest as f32).clamp(0.0, 1.0);
        let gap = if longest > 1 {
            ((plot.height - longest as f32 * min_h) / (longest - 1) as f32)
                .clamp(0.0, chart.sankey_node_gap)
        } else {
            chart.sankey_node_gap
        };
        let gaps = |c: &[usize]| gap * (c.len() as f32 - 1.0).max(0.0);
        let scale_for = |reserve: bool| {
            by_col
                .iter()
                .filter(|c| !c.is_empty())
                .map(|c| {
                    let sum: f64 = c.iter().map(|i| values[*i]).sum();
                    let room = if reserve { min_h * c.len() as f32 } else { 0.0 };
                    let free = (plot.height - gaps(c) - room).max(0.0);
                    if sum > 0.0 {
                        f64::from(free) / sum
                    } else {
                        f64::INFINITY
                    }
                })
                .fold(f64::INFINITY, f64::min)
        };
        let height = |v: f64, ky: f64| ((v * ky) as f32).max(min_h);
        let fits = |ky: f64| {
            by_col.iter().all(|c| {
                let total: f32 = c.iter().map(|i| height(values[*i], ky)).sum();
                total + gaps(c) <= plot.height + 1e-3
            })
        };
        let mut ky = scale_for(false);
        if !ky.is_finite() {
            ky = 1.0;
        }
        if !fits(ky) {
            ky = scale_for(true);
            if !ky.is_finite() {
                ky = 0.0;
            }
        }
        let step = if cols > 1 {
            (plot.width - chart.sankey_node) / (cols - 1) as f32
        } else {
            0.0
        };
        let mut y = vec![0.0f32; n];
        let mut h = vec![0.0f32; n];
        for (c, col) in by_col.iter().enumerate() {
            let mut cursor = plot.y;
            let total: f32 = col.iter().map(|i| height(values[*i], ky)).sum::<f32>() + gaps(col);
            cursor += ((plot.height - total) * 0.5).max(0.0);
            for &i in col {
                h[i] = height(values[i], ky);
                y[i] = cursor;
                cursor += h[i] + gap;
                out.nodes[i] =
                    LayoutRect::new(plot.x + step * c as f32, 0.0, chart.sankey_node, h[i]);
            }
        }
        // Relaxation: weighted center of the neighbours, and collisions.
        // Neighbours per node (in link order): (other node, weight).
        let mut ins: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
        let mut outs: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
        for (k, l) in self.links.iter().enumerate() {
            if self.valid[k] {
                ins[l.to].push((l.from, link_v(l) as f32));
                outs[l.from].push((l.to, link_v(l) as f32));
            }
        }
        for pass in 0..RELAX_PASSES {
            let forward = pass % 2 == 0;
            for cc in 0..cols {
                let c = if forward { cc } else { cols - 1 - cc };
                for &i in &by_col[c] {
                    let (mut sw, mut sy) = (0.0f32, 0.0f32);
                    let nb = if forward { &ins[i] } else { &outs[i] };
                    for &(other, w) in nb {
                        sw += w;
                        sy += w * (y[other] + h[other] * 0.5);
                    }
                    if sw > 0.0 {
                        let target = sy / sw - h[i] * 0.5;
                        y[i] += (target - y[i]) * 0.5;
                    }
                }
                resolve(&mut by_col[c], &mut y, &h, plot, gap);
            }
        }
        for (node, yy) in out.nodes.iter_mut().zip(&y) {
            node.y = *yy;
        }
        // Links stacked inside the nodes.
        let mut out_off = vec![0.0f32; n];
        let mut in_off = vec![0.0f32; n];
        let mut order: Vec<usize> = (0..self.links.len()).filter(|k| self.valid[*k]).collect();
        order.sort_by(|a, b| {
            let (la, lb) = (&self.links[*a], &self.links[*b]);
            (la.from, y[la.to])
                .partial_cmp(&(lb.from, y[lb.to]))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut tops0 = vec![0.0f32; self.links.len()];
        let thick = |l: &SankeyLink| (link_v(l) * ky) as f32;
        for &k in &order {
            let l = &self.links[k];
            tops0[k] = y[l.from] + out_off[l.from];
            out_off[l.from] += thick(l);
        }
        order.sort_by(|a, b| {
            let (la, lb) = (&self.links[*a], &self.links[*b]);
            (la.to, y[la.from])
                .partial_cmp(&(lb.to, y[lb.from]))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for &k in &order {
            let l = &self.links[k];
            let t1 = y[l.to] + in_off[l.to];
            in_off[l.to] += thick(l);
            let a = out.nodes[l.from];
            let b = out.nodes[l.to];
            out.links[k] = Some((a.x + a.width, tops0[k], b.x, t1, thick(l)));
        }
        out
    }

    /// Band of the link in `path` (emptied beforehand; the memory is reused).
    #[allow(clippy::too_many_arguments)]
    fn link_shape(path: &mut Path2D, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, p: f32) {
        let s = |u: f32| 3.0 * u * u - 2.0 * u * u * u;
        path.clear();
        for j in 0..=CURVE_STEPS {
            let u = j as f32 / CURVE_STEPS as f32 * p;
            let x = x0 + (x1 - x0) * u;
            let y = y0 + (y1 - y0) * s(u);
            if j == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        for j in (0..=CURVE_STEPS).rev() {
            let u = j as f32 / CURVE_STEPS as f32 * p;
            let x = x0 + (x1 - x0) * u;
            path.line_to(x, y0 + (y1 - y0) * s(u) + w);
        }
        path.close();
    }

    fn link_at(lk: (f32, f32, f32, f32, f32), x: f32) -> Option<(f32, f32)> {
        let (x0, y0, x1, y1, w) = lk;
        // A mirrored link runs from the right (x1 < x0).
        if x < x0.min(x1) || x > x0.max(x1) || x1 == x0 {
            return None;
        }
        let u = (x - x0) / (x1 - x0);
        let top = y0 + (y1 - y0) * (3.0 * u * u - 2.0 * u * u * u);
        Some((top, top + w))
    }
}

/// A link of the layout moved to `plot`.
fn moved(lk: LinkGeo, plot: LayoutRect) -> LinkGeo {
    let (x0, y0, x1, y1, w) = lk;
    (x0 + plot.x, y0 + plot.y, x1 + plot.x, y1 + plot.y, w)
}

/// Is `to` reachable from `from` through the accepted links of `from`'s
/// component? `seen[u] == stamp` marks the nodes this search visited.
fn reaches(
    adj: &[Vec<usize>],
    comp: &[usize],
    from: usize,
    to: usize,
    seen: &mut [u32],
    stamp: u32,
    stack: &mut Vec<usize>,
) -> bool {
    let c = comp[from];
    stack.clear();
    stack.push(from);
    while let Some(u) = stack.pop() {
        if u == to {
            return true;
        }
        if std::mem::replace(&mut seen[u], stamp) == stamp {
            continue;
        }
        stack.extend(adj[u].iter().copied().filter(|v| comp[*v] == c));
    }
    false
}

/// Strongly connected components (Tarjan, iterative): the component of each
/// node.
fn components(adj: &[Vec<usize>]) -> Vec<usize> {
    const NONE: usize = usize::MAX;
    let n = adj.len();
    let (mut index, mut low) = (vec![NONE; n], vec![0usize; n]);
    let mut on_stack = vec![false; n];
    let mut comp = vec![NONE; n];
    let (mut stack, mut calls) = (Vec::new(), Vec::<(usize, usize)>::new());
    let (mut next, mut count) = (0usize, 0usize);
    for root in 0..n {
        if index[root] != NONE {
            continue;
        }
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        calls.push((root, 0));
        while let Some(top) = calls.last_mut() {
            let (v, child) = *top;
            if let Some(&w) = adj[v].get(child) {
                top.1 += 1;
                if index[w] == NONE {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    calls.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            calls.pop();
            if let Some(&(u, _)) = calls.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    comp[w] = count;
                    if w == v {
                        break;
                    }
                }
                count += 1;
            }
        }
    }
    comp
}

/// Sorts the column by y and pushes apart overlapping nodes (from above and
/// from below), `gap` apart; the last pass keeps every node inside the plot.
fn resolve(col: &mut [usize], y: &mut [f32], h: &[f32], plot: LayoutRect, gap: f32) {
    col.sort_by(|a, b| y[*a].total_cmp(&y[*b]));
    let mut cursor = plot.y;
    for &i in col.iter() {
        if y[i] < cursor {
            y[i] = cursor;
        }
        cursor = y[i] + h[i] + gap;
    }
    let mut limit = plot.y + plot.height;
    for &i in col.iter().rev() {
        if y[i] + h[i] > limit {
            y[i] = limit - h[i];
        }
        // Never above the plot (it fits since `ky` and `gap`
        // were chosen for the fullest column).
        y[i] = y[i].max(plot.y);
        limit = y[i] - gap;
    }
}

impl Md3Plot<Sankey> {
    /// Sankey diagram from the node names and the links.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn sankey(nodes: Vec<String>, links: Vec<SankeyLink>) -> Self {
        Self::new(Sankey::new(nodes, links))
    }
}

impl Sankey {
    /// The data table with the headers in `strings`.
    fn table_for(&self, strings: &UiStrings) -> DataTable {
        let mut rows: Vec<(String, Vec<TableValue>)> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let (a, b) = self.flows(i);
                (
                    n.clone(),
                    vec![
                        TableValue::Num(self.node_value(i)),
                        TableValue::Num(a),
                        TableValue::Num(b),
                    ],
                )
            })
            .collect();
        for (k, l) in self.links.iter().enumerate() {
            let name = |i: usize| {
                self.nodes
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("#{i}"))
            };
            let mut label = format!("{} → {}", name(l.from), name(l.to));
            if !self.valid[k] {
                label.push_str(strings.sankey_ignored);
            }
            rows.push((
                label,
                vec![
                    TableValue::Num(l.value),
                    TableValue::Text(String::new()),
                    TableValue::Text(String::new()),
                ],
            ));
        }
        DataTable {
            headers: vec![
                strings.sankey_node_or_link.into(),
                strings.chart_value.into(),
                strings.sankey_inflow.into(),
                strings.sankey_outflow.into(),
            ],
            rows,
        }
    }
}

impl PlotSpec for Sankey {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.sankey_name
    }

    /// Items: the nodes and then the links.
    fn dims(&self) -> (usize, usize) {
        (self.nodes.len() + self.links.len(), 1)
    }

    /// An ignored link (a cycle, an invalid node or value) is
    /// in the table but not drawn, so it is no item (the keyboard landed on
    /// it with no anchor).
    fn has_item(&self, r: usize, c: usize) -> bool {
        let n = self.nodes.len();
        c == 0 && (r < n || r.checked_sub(n).is_some_and(|k| self.is_link_drawn(k)))
    }

    fn column_count(&self) -> Option<usize> {
        Some(4)
    }

    fn table(&self) -> DataTable {
        self.table_for(UiStrings::of(Locale::default()))
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        self.table_for(strings)
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, _c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let n = self.nodes.len();
        if r < n {
            let (a, b) = self.flows(r);
            return fill(
                strings.sankey_node,
                &[&self.nodes[r], &fmt.format(a), &fmt.format(b)],
            );
        }
        let Some(l) = self.links.get(r - n) else {
            return String::new();
        };
        let name = |i: usize| self.nodes.get(i).cloned().unwrap_or_default();
        let ignored = if self.is_link_drawn(r - n) {
            ""
        } else {
            strings.sankey_ignored
        };
        let v = if l.value.is_finite() {
            fmt.format(l.value)
        } else {
            strings.plot_no_data.to_owned()
        };
        format!("{} → {}: {v}{ignored}", name(l.from), name(l.to))
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let cols = self.column.iter().copied().max().map_or(0, |m| m + 1);
        let drawn = self.valid.iter().filter(|v| **v).count();
        // Each count is a phrase in the singular for one.
        let mut out = fill(
            strings.sankey_summary_parts,
            &[
                &count_phrase(
                    strings,
                    self.nodes.len(),
                    strings.sankey_nodes_one,
                    strings.sankey_nodes_other,
                ),
                &count_phrase(
                    strings,
                    cols,
                    strings.sankey_columns_one,
                    strings.sankey_columns_other,
                ),
                &count_phrase(
                    strings,
                    drawn,
                    strings.sankey_links_one,
                    strings.sankey_links_other,
                ),
            ],
        );
        if drawn < self.links.len() {
            out.push_str(&count_phrase(
                strings,
                self.links.len() - drawn,
                strings.sankey_ignored_links_one,
                strings.sankey_ignored_links,
            ));
        }
        let mut order: Vec<usize> = (0..self.links.len()).filter(|k| self.valid[*k]).collect();
        order.sort_by(|a, b| self.links[*b].value.total_cmp(&self.links[*a].value));
        let top: Vec<String> = order
            .iter()
            .take(3)
            .map(|k| self.item_text_in(self.nodes.len() + k, 0, fmt, strings))
            .collect();
        if !top.is_empty() {
            out.push_str(&fill(strings.sankey_largest, &[&top.join("; ")]));
        }
        out
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let p = cx.progress.clamp(0.0, 1.0);
        let plot = cx.scales.plot;
        let lay = self.layout(&cx.scales);
        let mut path = Path2D::new();
        for (k, lk) in lay.links.iter().enumerate() {
            let Some((x0, y0, x1, y1, w)) = lk.map(|lk| moved(lk, plot)) else {
                continue;
            };
            let from = self.links[k].from;
            let color = CanvasColor::from_argb(palette_color(cx.theme, from).0);
            Self::link_shape(&mut path, x0, y0, x1, y1, w, p);
            cx.canvas.fill_path(&path, color.with_alpha(0.35));
        }
        for (i, r) in lay.nodes.iter().enumerate() {
            let r = at(plot, *r);
            let color = CanvasColor::from_argb(palette_color(cx.theme, i).0);
            let h = r.height * p;
            cx.canvas.fill_rect(
                LayoutRect::new(r.x, r.y + (r.height - h) * 0.5, r.width, h),
                color,
            );
        }
        self.nodes.len() + self.links.len()
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let lay = self.layout(sc);
        let n = self.nodes.len();
        if r < n {
            let b = at(sc.plot, *lay.nodes.get(r)?);
            return Some((b.x + b.width * 0.5, b.y + b.height * 0.5));
        }
        let (x0, y0, x1, y1, w) = moved((*lay.links.get(r - n)?)?, sc.plot);
        let xm = (x0 + x1) * 0.5;
        Some((xm, (y0 + y1) * 0.5 + w * 0.5))
    }

    fn hit(&self, sc: &PlotScales, x: f32, y: f32) -> Option<(usize, usize)> {
        let lay = self.layout(sc);
        // In the layout's coordinates (at the origin), so nothing moves.
        let (x, y) = (x - sc.plot.x, y - sc.plot.y);
        for (i, b) in lay.nodes.iter().enumerate() {
            if x >= b.x - 2.0 && x <= b.x + b.width + 2.0 && y >= b.y && y <= b.y + b.height {
                return Some((i, 0));
            }
        }
        // The thinnest link under the pointer (thin ones sit on top).
        let mut best: Option<(usize, f32)> = None;
        for (k, lk) in lay.links.iter().enumerate() {
            let Some(lk) = *lk else {
                continue;
            };
            if let Some((top, bottom)) = Self::link_at(lk, x) {
                if y >= top - 1.0 && y <= bottom + 1.0 && best.is_none_or(|(_, w)| lk.4 < w) {
                    best = Some((k, lk.4));
                }
            }
        }
        best.map(|(k, _)| (self.nodes.len() + k, 0))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        let lay = self.layout(sc);
        let n = self.nodes.len();
        if r >= n {
            // A link highlights its band's bounding box (it
            // indexed the nodes with `r >= n` and never highlighted).
            let (x0, y0, x1, y1, w) = moved((*lay.links.get(r - n)?)?, sc.plot);
            let (top, bottom) = (y0.min(y1), y0.max(y1) + w);
            return Some((
                LayoutRect::new(x0.min(x1), top - 2.0, (x1 - x0).abs(), bottom - top + 4.0),
                3.0,
            ));
        }
        let b = at(sc.plot, *lay.nodes.get(r)?);
        Some((
            LayoutRect::new(b.x - 3.0, b.y - 3.0, b.width + 6.0, b.height + 6.0),
            3.0,
        ))
    }

    fn item_color(&self, theme: &ThemeManager, r: usize, _c: usize) -> md3_design::color::Argb {
        let n = self.nodes.len();
        let i = if r < n {
            r
        } else {
            self.links.get(r - n).map_or(0, |l| l.from)
        };
        palette_color(theme, i)
    }

    fn labels(
        &self,
        sc: &PlotScales,
        _theme: &ThemeManager,
        fmt: &NumberFormat,
        _m: Measure<'_>,
    ) -> Vec<PlotLabel> {
        let lay = self.layout(sc);
        let last = self.column.iter().copied().max().unwrap_or(0);
        lay.nodes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.height > 0.0)
            .map(|(i, b)| {
                let b = at(sc.plot, *b);
                let text = format!("{} ({})", self.nodes[i], fmt.format(self.node_value(i)));

                let y = b.y + b.height * 0.5;
                // The labels face the inside of the flow: towards its end, and
                // the last column's towards its start (mirrored right
                // to left).
                let towards_start = self.column[i] == last && last > 0;
                if towards_start != sc.mirror {
                    PlotLabel::new(text, b.x - 6.0, y).align(LabelAlign::End)
                } else {
                    PlotLabel::new(text, b.x + b.width + 6.0, y).align(LabelAlign::Start)
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn columns_flows_and_cycles() {
        let s = Sankey::new(
            names(&["A", "B", "C", "D"]),
            vec![
                SankeyLink::new(0, 1, 5.0),
                SankeyLink::new(0, 2, 3.0),
                SankeyLink::new(1, 3, 4.0),
                SankeyLink::new(2, 3, 3.0),
                SankeyLink::new(3, 0, 1.0), // ciclo: ignorada
                SankeyLink::new(1, 1, 1.0), // self-link: ignored
            ],
        );
        assert_eq!(s.column, vec![0, 1, 1, 2]);
        assert!(!s.is_link_drawn(4) && !s.is_link_drawn(5));
        assert_eq!(s.node_value(0), 8.0);
        assert_eq!(s.node_value(3), 7.0);
        let plot = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
        let lay = s.layout(&PlotScales {
            plot,
            x: crate::plot::AxisMap::None,
            y: crate::plot::AxisMap::None,
            mirror: false,
            chart: md3_design::ComponentMetrics::MATERIAL3.chart,
        });
        for r in &lay.nodes {
            assert!(r.y >= -0.01 && r.y + r.height <= 300.01, "{r:?}");
        }
        // Nodes in the same column do not overlap.
        let (b, c) = (lay.nodes[1], lay.nodes[2]);
        assert!(b.y + b.height <= c.y + 0.01 || c.y + c.height <= b.y + 0.01);
        // The thickness of A's outgoing links adds up to A's height.
        let w: f32 = lay.links[..2].iter().flatten().map(|l| l.4).sum();
        assert!((w - lay.nodes[0].height).abs() < 0.5);
    }
}
