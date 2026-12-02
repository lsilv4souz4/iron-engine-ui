//! CSS Grid layout, following CSS Grid Layout Module Level 1:
//! explicit and implicit grid (§7), placement and auto-placement (§8.5),
//! the track sizing algorithm (§11) and alignment (§10).
//!
//! Line names and named areas (§7.3, §8.3) too, baseline alignment and the
//! `safe` keyword (CSS Box Alignment 3), subgrid (CSS Grid 2)
//! and the size keywords of items. Left out on purpose: more than
//! `MAX_TRACKS` lines, scrollbar gutters and block layout.

use crate::edges::PhysicalEdge;
use crate::flex::{
    align_in_direction, align_of, clamp, compute, first_baseline, padding_border, relative_offset,
    resolve_border, resolve_direction, resolve_margins, shrink_available, zero_subtree,
    AvailableSpace, Bounds,
};
use crate::grid_style::{
    GridArea, GridLine, GridName, GridPlacement, GridTemplate, MaxTrack, MinTrack, Repetition,
    TrackListItem, TrackSize,
};
use crate::length::{Length, Size};
use crate::stored_style::NodeStyle;
use crate::style::{
    AlignContent, AlignItems, Direction, Display, JustifyContent, Overflow, PositionType,
};
use crate::tree::{Layout, LayoutError, LayoutTree, NodeId};

/// Tracks beyond this many in one axis are not created, and line numbers
/// and spans are clamped to it. A refusal by design (Chrome's limit is far
/// higher): a grid of more lines is a data table, which the virtualised
/// widgets lay out instead.
const MAX_TRACKS: i32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Column,
    Row,
}

/// One track while it is sized.
#[derive(Debug, Clone, Copy)]
struct Track {
    /// The sizing functions of this pass (percentages become `auto` when
    /// they cannot resolve).
    size: TrackSize,
    /// The sizing functions as the template gives them.
    spec: TrackSize,
    base: f32,
    limit: f32,
    /// A repeated `auto-fit` track with no item: it collapses.
    collapsed: bool,
    infinitely_growable: bool,
}

impl Track {
    fn new(size: TrackSize) -> Self {
        Self {
            size,
            spec: size,
            base: 0.0,
            limit: f32::INFINITY,
            collapsed: false,
            infinitely_growable: false,
        }
    }

    fn flex(&self) -> Option<f32> {
        match self.size.max {
            MaxTrack::Fr(f) => Some(f.max(0.0)),
            _ => None,
        }
    }
}

/// One grid item.
#[derive(Debug, Clone, Copy)]
struct Item {
    id: NodeId,
    /// The placement properties; the rest of the style is read from the
    /// tree where needed (a copy per item would cost a full `Style`).
    grid_row: GridPlacement,
    grid_column: GridPlacement,
    /// Track ranges, `[start, end)`, in the tracks of the final grid.
    column: (usize, usize),
    row: (usize, usize),
    /// Cached contributions on the axis being sized.
    min_content: Option<f32>,
    max_content: Option<f32>,
    minimum: Option<f32>,
    /// A baseline-aligned item's shim: the distance its top moves
    /// down so its baseline meets the row's (§10.4). It extends the item's
    /// row contributions and places it.
    baseline_shim: f32,
    /// The item takes part in baseline alignment on its row.
    baseline_aligned: bool,
}

/// A placement resolved on one axis, in explicit-line coordinates
/// (0 = first explicit line), or the span of an auto-placed item.
#[derive(Debug, Clone, Copy)]
enum Resolved {
    Definite(i32, i32),
    Auto(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Start,
    End,
}

/// The explicit lines (0 = the first) that carry `name`, in order.
fn lines_named(
    names: &[Vec<GridName>],
    name: GridName,
) -> impl DoubleEndedIterator<Item = i32> + '_ {
    names
        .iter()
        .enumerate()
        .filter(move |(_, line)| line.contains(&name))
        .map(|(i, _)| i as i32)
}

/// The `n`th line named `name` (§8.3.1); negative `n` counts from the end.
/// Past the named explicit lines, every implicit line counts as named.
fn nth_named(names: &[Vec<GridName>], name: GridName, n: i32) -> i32 {
    let last = names.len() as i32 - 1;
    if n > 0 {
        let found: Vec<i32> = lines_named(names, name).collect();
        match found.get((n - 1) as usize) {
            Some(&line) => line,
            None => last + (n - found.len() as i32),
        }
    } else {
        let found: Vec<i32> = lines_named(names, name).rev().collect();
        let k = -n;
        match found.get((k - 1) as usize) {
            Some(&line) => line,
            None => -(k - found.len() as i32),
        }
    }
}

/// A line that names a position by itself (a number or a name), in
/// explicit-line indices; `None` for `auto`, spans and invalid lines.
fn definite_line(
    line: GridLine,
    side: Side,
    explicit_lines: i32,
    names: &[Vec<GridName>],
) -> Option<i32> {
    let index = match line {
        GridLine::Line(0) | GridLine::NamedLine(_, 0) => return None,
        GridLine::Line(n) if n > 0 => i32::from(n) - 1,
        GridLine::Line(n) => explicit_lines + i32::from(n),
        GridLine::Name(name) => {
            // An area's edge first, then the first line with the name.
            let edge = name.with_suffix(match side {
                Side::Start => "-start",
                Side::End => "-end",
            });
            lines_named(names, edge)
                .next()
                .unwrap_or_else(|| nth_named(names, name, 1))
        }
        GridLine::NamedLine(name, n) => nth_named(names, name, i32::from(n)),
        GridLine::Auto | GridLine::Span(_) | GridLine::NamedSpan(..) => return None,
    };
    Some(index.clamp(-MAX_TRACKS, MAX_TRACKS))
}

/// A span measured from the definite line `from`: forward for an end edge,
/// backward for a start edge. A named span stops at the nth line with the
/// name; past the named lines, implicit lines count as named.
fn span_from(line: GridLine, from: i32, forward: bool, names: &[Vec<GridName>]) -> Option<i32> {
    let last = names.len() as i32 - 1;
    let to = match line {
        GridLine::Span(n) => {
            let n = i32::from(n.max(1));
            if forward {
                from + n
            } else {
                from - n
            }
        }
        GridLine::NamedSpan(name, n) => {
            let n = i32::from(n.max(1));
            let found: Vec<i32> = if forward {
                lines_named(names, name).filter(|&l| l > from).collect()
            } else {
                lines_named(names, name)
                    .rev()
                    .filter(|&l| l < from)
                    .collect()
            };
            match found.get((n - 1) as usize) {
                Some(&l) => l,
                None if forward => from.max(last) + (n - found.len() as i32),
                None => from.min(0) - (n - found.len() as i32),
            }
        }
        _ => return None,
    };
    Some(to.clamp(-MAX_TRACKS, MAX_TRACKS))
}

/// The start and end lines of a placement once names, numbers and spans
/// against a definite edge are resolved (§8.3); `None` where an edge stays
/// automatic.
fn resolve_lines(
    p: GridPlacement,
    explicit_lines: i32,
    names: &[Vec<GridName>],
) -> (Option<i32>, Option<i32>) {
    let start = definite_line(p.start, Side::Start, explicit_lines, names);
    let end = definite_line(p.end, Side::End, explicit_lines, names);
    let start = start.or_else(|| end.and_then(|e| span_from(p.start, e, false, names)));
    let end = end.or_else(|| start.and_then(|s| span_from(p.end, s, true, names)));
    match (start, end) {
        (Some(a), Some(b)) if a == b => (Some(a), Some(a + 1)),
        (Some(a), Some(b)) => (Some(a.min(b)), Some(a.max(b))),
        other => other,
    }
}

fn resolve_placement(p: GridPlacement, explicit_lines: i32, names: &[Vec<GridName>]) -> Resolved {
    match resolve_lines(p, explicit_lines, names) {
        (Some(a), Some(b)) => Resolved::Definite(a, b),
        (Some(a), None) => Resolved::Definite(a, a + 1),
        (None, Some(b)) => Resolved::Definite(b - 1, b),
        // Auto-placed: a number span keeps its size; a named span is one
        // track (§8.3.1).
        (None, None) => match (p.start, p.end) {
            (GridLine::Span(n), _) | (GridLine::Auto, GridLine::Span(n)) => {
                Resolved::Auto(i32::from(n.max(1)).min(MAX_TRACKS))
            }
            _ => Resolved::Auto(1),
        },
    }
}

/// A track size's fixed value against a definite container size.
fn fixed_min(min: MinTrack, basis: Option<f32>) -> Option<f32> {
    match min {
        MinTrack::Points(v) => Some(v.max(0.0)),
        MinTrack::Percent(p) => basis.map(|b| (p * b / 100.0).max(0.0)),
        _ => None,
    }
}

fn fixed_max(max: MaxTrack, basis: Option<f32>) -> Option<f32> {
    match max {
        MaxTrack::Points(v) => Some(v.max(0.0)),
        MaxTrack::Percent(p) => basis.map(|b| (p * b / 100.0).max(0.0)),
        _ => None,
    }
}

/// The explicit tracks of one axis with `repeat()` expanded (§7.2.3): their
/// sizes, which may collapse (`auto-fit`), and the names of each line
/// (one more line than tracks).
struct ExplicitTracks {
    sizes: Vec<TrackSize>,
    fit: Vec<bool>,
    names: Vec<Vec<GridName>>,
}

/// The track sizes of a list, `repeat()` contents included once.
fn sizes_of(list: &[TrackListItem]) -> impl Iterator<Item = &TrackSize> {
    list.iter().filter_map(|item| match item {
        TrackListItem::Track(t) => Some(t),
        _ => None,
    })
}

fn explicit_tracks(
    list: &[TrackListItem],
    inner: Option<f32>,
    max_inner: Option<f32>,
    min_inner: Option<f32>,
    gap: f32,
) -> ExplicitTracks {
    // The size a track counts for when repetitions are counted.
    let counted = |t: &TrackSize, basis: Option<f32>| -> Option<f32> {
        let max = fixed_max(t.max, basis);
        let min = fixed_min(t.min, basis);
        match (max, min) {
            (Some(max), Some(min)) => Some(max.max(min)),
            (Some(max), None) => Some(max),
            (None, Some(min)) => Some(min),
            (None, None) => None,
        }
    };
    let mut repetitions = 1usize;
    if let Some(tracks) = list.iter().find_map(|item| match item {
        TrackListItem::Repeat(Repetition::AutoFill | Repetition::AutoFit, t) => Some(t),
        _ => None,
    }) {
        let basis = inner.or(max_inner);
        let others: Option<f32> = list
            .iter()
            .filter_map(|item| match item {
                TrackListItem::Track(t) => Some(counted(t, basis)),
                TrackListItem::Repeat(Repetition::Count(n), ts) => Some(
                    sizes_of(ts)
                        .map(|t| counted(t, basis))
                        .sum::<Option<f32>>()
                        .map(|s| s * f32::from(*n)),
                ),
                _ => None,
            })
            .sum::<Option<f32>>();
        let fixed_count: usize = list
            .iter()
            .map(|item| match item {
                TrackListItem::Track(_) => 1,
                TrackListItem::Repeat(Repetition::Count(n), ts) => {
                    usize::from(*n) * sizes_of(ts).count()
                }
                _ => 0,
            })
            .sum();
        let repeat_size: Option<f32> = sizes_of(tracks).map(|t| counted(t, basis)).sum();
        let repeat_len = sizes_of(tracks).count();
        if let (Some(repeat_size), Some(others)) = (repeat_size, others) {
            let per = repeat_size + gap * repeat_len as f32;
            let fixed = others + gap * fixed_count as f32;
            if per > 0.0 {
                if let Some(space) = inner.or(max_inner) {
                    // Largest count that does not overflow (at least 1).
                    let n = ((space + gap - fixed) / per).floor();
                    repetitions = (n.max(1.0) as usize).min(MAX_TRACKS as usize);
                } else if let Some(min) = min_inner {
                    // Smallest count that reaches the minimum.
                    let n = ((min + gap - fixed) / per).ceil();
                    repetitions = (n.max(1.0) as usize).min(MAX_TRACKS as usize);
                }
            }
        }
    }
    let mut out = ExplicitTracks {
        sizes: Vec::new(),
        fit: Vec::new(),
        names: vec![Vec::new()],
    };
    // Adds one item; names go to the line after the tracks so far.
    let push = |out: &mut ExplicitTracks, item: &TrackListItem, fit: bool| match item {
        TrackListItem::Track(t) => {
            out.sizes.push(*t);
            out.fit.push(fit);
            out.names.push(Vec::new());
        }
        TrackListItem::Names(names) => {
            if let Some(line) = out.names.last_mut() {
                line.extend(names.iter().copied());
            }
        }
        TrackListItem::Repeat(..) | TrackListItem::Subgrid(_) => {}
    };
    for item in list {
        match item {
            TrackListItem::Repeat(r, inner_items) => {
                let (times, fit) = match r {
                    Repetition::Count(n) => (usize::from(*n), false),
                    other => (repetitions, *other == Repetition::AutoFit),
                };
                for _ in 0..times {
                    for inner_item in inner_items {
                        push(&mut out, inner_item, fit);
                    }
                }
            }
            other => push(&mut out, other, false),
        }
    }
    out
}

/// Grows the explicit tracks to hold the named areas and names their edge
/// lines `<name>-start` and `<name>-end` (§7.3).
fn add_areas(
    out: &mut ExplicitTracks,
    areas: &[GridArea],
    span: impl Fn(&GridArea) -> (u16, u16),
    auto: &[TrackSize],
) {
    let needed = areas
        .iter()
        .map(|a| usize::from(span(a).1))
        .max()
        .unwrap_or(0);
    while out.sizes.len() < needed {
        // Tracks the areas add are sized like implicit ones.
        let size = if auto.is_empty() {
            TrackSize::auto()
        } else {
            auto.get(out.sizes.len() % auto.len())
                .copied()
                .unwrap_or_default()
        };
        out.sizes.push(size);
        out.fit.push(false);
        out.names.push(Vec::new());
    }
    for area in areas {
        let (start, end) = span(area);
        if let Some(line) = out.names.get_mut(usize::from(start)) {
            line.push(area.name.with_suffix("-start"));
        }
        if let Some(line) = out.names.get_mut(usize::from(end)) {
            line.push(area.name.with_suffix("-end"));
        }
    }
}

/// The occupancy of the grid during auto-placement, in final track indices.
#[derive(Debug, Default)]
struct Occupancy {
    cells: Vec<Vec<bool>>,
    columns: usize,
}

impl Occupancy {
    fn fits(&self, rows: (usize, usize), cols: (usize, usize)) -> bool {
        (rows.0..rows.1).all(|r| {
            self.cells
                .get(r)
                .is_none_or(|row| (cols.0..cols.1).all(|c| !row.get(c).copied().unwrap_or(false)))
        })
    }

    fn mark(&mut self, rows: (usize, usize), cols: (usize, usize)) {
        if self.cells.len() < rows.1 {
            self.cells.resize(rows.1, Vec::new());
        }
        for r in rows.0..rows.1 {
            if let Some(row) = self.cells.get_mut(r) {
                if row.len() < cols.1 {
                    row.resize(cols.1, false);
                }
                for c in cols.0..cols.1 {
                    if let Some(cell) = row.get_mut(c) {
                        *cell = true;
                    }
                }
            }
        }
        self.columns = self.columns.max(cols.1);
    }
}

/// Places the items (§8.5). Returns, per axis, how many implicit tracks
/// come before the explicit grid and the total track count.
#[allow(clippy::too_many_arguments)]
fn place_items(
    items: &mut [Item],
    template: &GridTemplate,
    explicit_columns: usize,
    explicit_rows: usize,
    names: (&[Vec<GridName>], &[Vec<GridName>]),
) -> (usize, usize, usize, usize) {
    let column_flow = template.auto_flow.is_column();
    let dense = template.auto_flow.is_dense();
    let ec = explicit_columns as i32 + 1;
    let er = explicit_rows as i32 + 1;
    // In the "flow" axis items are packed; the other is the "fixed" axis.
    let resolved: Vec<(Resolved, Resolved)> = items
        .iter()
        .map(|i| {
            (
                resolve_placement(i.grid_column, ec, names.0),
                resolve_placement(i.grid_row, er, names.1),
            )
        })
        .collect();
    // Implicit tracks before the explicit grid (negative lines).
    let mut before_c = 0i32;
    let mut before_r = 0i32;
    for (c, r) in &resolved {
        if let Resolved::Definite(s, _) = c {
            before_c = before_c.max(-s);
        }
        if let Resolved::Definite(s, _) = r {
            before_r = before_r.max(-s);
        }
    }
    let to_index = |line: i32, before: i32| (line + before).max(0) as usize;

    // Swap to (flow = minor axis in which auto items advance, major).
    // For row flow, the cursor walks columns within a row.
    let (mut occ, mut major_count, mut minor_count) = (Occupancy::default(), 0usize, 0usize);
    let minor_explicit = if column_flow {
        explicit_rows
    } else {
        explicit_columns
    } + if column_flow {
        before_r as usize
    } else {
        before_c as usize
    };
    let major_explicit = if column_flow {
        explicit_columns + before_c as usize
    } else {
        explicit_rows + before_r as usize
    };
    // (major range, minor range) per item, once placed.
    type Area = ((usize, usize), (usize, usize));
    let mut placed: Vec<Option<Area>> = vec![None; items.len()];
    let split = |c: Resolved, r: Resolved| if column_flow { (c, r) } else { (r, c) };
    let before_major = if column_flow { before_c } else { before_r };
    let before_minor = if column_flow { before_r } else { before_c };

    // 1. Items with definite positions on both axes.
    for (index, (c, r)) in resolved.iter().enumerate() {
        let (major, minor) = split(*c, *r);
        if let (Resolved::Definite(a, b), Resolved::Definite(x, y)) = (major, minor) {
            let maj = (to_index(a, before_major), to_index(b, before_major));
            let min = (to_index(x, before_minor), to_index(y, before_minor));
            occ.mark(maj, min);
            if let Some(slot) = placed.get_mut(index) {
                *slot = Some((maj, min));
            }
        }
    }
    minor_count = minor_count.max(minor_explicit);
    // The minor-axis size: explicit, definite placements, and auto spans.
    for (index, (c, r)) in resolved.iter().enumerate() {
        let (_, minor) = split(*c, *r);
        match minor {
            Resolved::Definite(_, y) => minor_count = minor_count.max(to_index(y, before_minor)),
            Resolved::Auto(span) => minor_count = minor_count.max(span as usize),
        }
        if let Some((maj, _)) = placed.get(index).copied().flatten() {
            major_count = major_count.max(maj.1);
        }
    }
    major_count = major_count.max(major_explicit);

    // 2. Items locked to a major track (definite major position).
    let mut cursors: Vec<usize> = Vec::new();
    for (index, (c, r)) in resolved.iter().enumerate() {
        if placed.get(index).copied().flatten().is_some() {
            continue;
        }
        let (major, minor) = split(*c, *r);
        if let (Resolved::Definite(a, b), Resolved::Auto(span)) = (major, minor) {
            let maj = (to_index(a, before_major), to_index(b, before_major));
            if cursors.len() < maj.1 {
                cursors.resize(maj.1, 0);
            }
            let mut start = if dense {
                0
            } else {
                cursors.get(maj.0).copied().unwrap_or(0)
            };
            let span = span as usize;
            while !occ.fits(maj, (start, start + span)) {
                start += 1;
            }
            let min = (start, start + span);
            occ.mark(maj, min);
            if !dense {
                if let Some(cur) = cursors.get_mut(maj.0) {
                    *cur = min.1;
                }
            }
            minor_count = minor_count.max(min.1);
            major_count = major_count.max(maj.1);
            if let Some(slot) = placed.get_mut(index) {
                *slot = Some((maj, min));
            }
        }
    }

    // 3. Everything else, with the auto-placement cursor.
    let (mut cur_major, mut cur_minor) = (0usize, 0usize);
    for (index, (c, r)) in resolved.iter().enumerate() {
        if placed.get(index).copied().flatten().is_some() {
            continue;
        }
        let (major, minor) = split(*c, *r);
        if dense {
            cur_major = 0;
            cur_minor = 0;
        }
        let span_major = match major {
            Resolved::Auto(s) => s as usize,
            Resolved::Definite(..) => 1,
        };
        let (maj, min) = match minor {
            Resolved::Definite(x, y) => {
                let min = (to_index(x, before_minor), to_index(y, before_minor));
                if !dense && min.0 < cur_minor {
                    cur_major += 1;
                }
                let mut row = cur_major;
                while !occ.fits((row, row + span_major), min) {
                    row += 1;
                }
                ((row, row + span_major), min)
            }
            Resolved::Auto(span) => {
                let span = (span as usize).min(minor_count.max(1));
                let mut row = cur_major;
                let mut col = cur_minor;
                loop {
                    if col + span > minor_count.max(span) {
                        row += 1;
                        col = 0;
                        continue;
                    }
                    if occ.fits((row, row + span_major), (col, col + span)) {
                        break;
                    }
                    col += 1;
                }
                ((row, row + span_major), (col, col + span))
            }
        };
        occ.mark(maj, min);
        cur_major = maj.0;
        cur_minor = min.1;
        major_count = major_count.max(maj.1);
        minor_count = minor_count.max(min.1);
        if let Some(slot) = placed.get_mut(index) {
            *slot = Some((maj, min));
        }
    }

    for (item, place) in items.iter_mut().zip(placed) {
        if let Some((maj, min)) = place {
            if column_flow {
                item.column = maj;
                item.row = min;
            } else {
                item.row = maj;
                item.column = min;
            }
        }
    }
    let _ = occ.columns;
    if column_flow {
        (
            before_c as usize,
            major_count,
            before_r as usize,
            minor_count,
        )
    } else {
        (
            before_c as usize,
            minor_count,
            before_r as usize,
            major_count,
        )
    }
}

/// Builds the final tracks of one axis: implicit ones before the explicit
/// grid, the explicit ones, and implicit ones after.
fn build_tracks(
    explicit: &[TrackSize],
    fit: &[bool],
    auto: &[TrackSize],
    before: usize,
    total: usize,
) -> (Vec<Track>, Vec<bool>) {
    let auto_at = |i: isize| -> TrackSize {
        if auto.is_empty() {
            return TrackSize::auto();
        }
        let n = auto.len() as isize;
        auto.get(i.rem_euclid(n) as usize)
            .copied()
            .unwrap_or_default()
    };
    let mut tracks = Vec::with_capacity(total);
    let mut fits = Vec::with_capacity(total);
    for index in 0..total {
        let offset = index as isize - before as isize;
        let size = if offset < 0 {
            auto_at(offset)
        } else if let Some(t) = explicit.get(offset as usize) {
            *t
        } else {
            auto_at(offset - explicit.len() as isize)
        };
        tracks.push(Track::new(size));
        fits.push(offset >= 0 && fit.get(offset as usize).copied().unwrap_or(false));
    }
    (tracks, fits)
}

/// What the grid is being sized for on an axis.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Space {
    /// A definite inner size.
    Definite(f32),
    /// The min-content size of the grid is asked for.
    MinContent,
    /// The max-content size of the grid is asked for.
    MaxContent,
    /// No size and no intrinsic request: an `auto` height. Items count with
    /// their real minimum contributions and tracks grow to their limits.
    Indefinite,
}

/// Everything track sizing needs about the container.
struct Sizing<'a> {
    axis: Axis,
    space: Space,
    /// Percentage basis of the tracks (the inner size when definite).
    basis: Option<f32>,
    gap: f32,
    /// Sizes of the other axis's tracks, when known (rows are sized after
    /// columns).
    other: Option<&'a [Track]>,
    other_gap: f32,
    dir: Direction,
    /// Inner size of the container on the other axis, when definite.
    other_inner: Option<f32>,
    /// The container's `justify_items`.
    justify_items: AlignItems,
}

fn span_size(tracks: &[Track], range: (usize, usize), gap: f32) -> f32 {
    let slice = tracks.get(range.0..range.1).unwrap_or_default();
    let visible = slice.iter().filter(|t| !t.collapsed).count();
    slice.iter().map(|t| t.base).sum::<f32>() + gap * visible.saturating_sub(1) as f32
}

impl Item {
    fn range(&self, axis: Axis) -> (usize, usize) {
        match axis {
            Axis::Column => self.column,
            Axis::Row => self.row,
        }
    }
}

/// An item's outer contributions on an axis (§11.5): min-content,
/// max-content and minimum, margins included.
fn contributions(
    tree: &mut LayoutTree,
    item: &mut Item,
    s: &Sizing,
    tracks: &[Track],
) -> Result<(f32, f32, f32), LayoutError> {
    if let (Some(a), Some(b), Some(c)) = (item.min_content, item.max_content, item.minimum) {
        return Ok((a, b, c));
    }
    // A subgrid measures with the other axis's tracks (sized
    // already) and nothing on this one (its content sizes this axis).
    hand_down_subgrid(tree, item, None, 0.0, None, 0.0)?;
    match s.axis {
        Axis::Column => hand_down_subgrid(tree, item, None, 0.0, s.other, s.other_gap)?,
        Axis::Row => hand_down_subgrid(tree, item, s.other, s.other_gap, None, 0.0)?,
    }
    let st = tree.stored_style(item.id)?;
    let dir = resolve_direction(st.direction, s.dir);
    // The grid area is the containing block of the item's percentages.
    let other_area = s
        .other
        .map(|t| span_size(t, item.range(other_axis(s.axis)), s.other_gap));
    let parent = match s.axis {
        Axis::Column => Size::new(None, other_area.or(s.other_inner)),
        Axis::Row => Size::new(other_area, None),
    };
    let bounds = Bounds::of(st, dir, parent);
    let margin = resolve_margins(st, dir, parent.width).sides;
    let (margin_axis, margin_other) = match s.axis {
        Axis::Column => (margin.horizontal(), margin.vertical()),
        Axis::Row => (margin.vertical(), margin.horizontal()),
    };
    // The other axis: rows are measured at their column width (stretched
    // when the item stretches, else fit into the area).
    let other_known = match (s.axis, other_area) {
        (Axis::Row, Some(width)) => {
            let justify = justify_self(st, s.justify_items, dir == s.dir);
            let stretch = justify == AlignItems::Stretch
                && bounds.size.width.is_none()
                && !bounds.keyword.width
                && st.aspect_ratio.is_none()
                && !(st.rare.margin.resolve(PhysicalEdge::Left, dir).is_auto()
                    || st.rare.margin.resolve(PhysicalEdge::Right, dir).is_auto());
            if stretch {
                Some(bounds.clamp_width((width - margin_other).max(0.0)))
            } else {
                None
            }
        }
        _ => None,
    };
    // What the minimum contribution needs from the style, read before the
    // measures (which need the tree).
    let (min_style, preferred) = match s.axis {
        Axis::Column => (st.min_size.width, st.size.width),
        Axis::Row => (st.min_size.height, st.size.height),
    };
    let not_scroll = matches!(st.overflow, Overflow::Visible | Overflow::Auto);
    let other_room = match (s.axis, other_area) {
        (Axis::Row, Some(width)) => AvailableSpace::Definite((width - margin_other).max(0.0)),
        _ => AvailableSpace::MaxContent,
    };
    let measure = |tree: &mut LayoutTree, mode: AvailableSpace| -> Result<f32, LayoutError> {
        let (known, available) = match s.axis {
            Axis::Column => (
                Size::new(None, None),
                Size::new(mode, AvailableSpace::MaxContent),
            ),
            Axis::Row => (Size::new(other_known, None), Size::new(other_room, mode)),
        };
        let size = compute(tree, item.id, known, parent, available, false, dir)?;
        Ok(match s.axis {
            Axis::Column => size.width,
            Axis::Row => size.height,
        })
    };
    // In the block axis the min- and max-content sizes are one size: the
    // height at the given width (CSS Sizing 3 §5.1), so one measure does.
    let max_content = measure(tree, AvailableSpace::MaxContent)? + margin_axis;
    let min_content = match s.axis {
        Axis::Row => max_content,
        Axis::Column => measure(tree, AvailableSpace::MinContent)? + margin_axis,
    };
    // Minimum contribution: the specified minimum, else the automatic one
    // (content-based for items that are not scroll containers).
    let (specified, min_size, pb) = match s.axis {
        Axis::Column => (bounds.size.width, bounds.min.width, bounds.pb.horizontal()),
        Axis::Row => (bounds.size.height, bounds.min.height, bounds.pb.vertical()),
    };
    // A percentage minimum that cannot resolve yet (it depends on the
    // tracks being sized) counts as zero, not as `auto` (CSS Sizing 3 §5.2.1).
    let min_size = min_size.or(matches!(min_style, Length::Percent(_)).then_some(0.0));
    // §6.6: the automatic minimum is content-based only for an item that
    // is not a scroll container, spans a track with an `auto` minimum and,
    // spanning several tracks, none of them flexible; else it is zero.
    let range = item.range(s.axis);
    let spanned = tracks.get(range.0..range.1).unwrap_or_default();
    let content_based = not_scroll
        && spanned.iter().any(|t| t.size.min == MinTrack::Auto)
        && (spanned.len() <= 1 || spanned.iter().all(|t| t.flex().is_none()));
    // Fixed maxima of the spanned tracks clamp the content-based minimum.
    let fixed_cap: Option<f32> = spanned
        .iter()
        .map(|t| fixed_max(t.size.max, s.basis))
        .sum::<Option<f32>>()
        .map(|sum| sum + s.gap * spanned.len().saturating_sub(1) as f32);
    let max_size = match s.axis {
        Axis::Column => bounds.max.width,
        Axis::Row => bounds.max.height,
    };
    // §11.5: an item with a definite preferred size (not a percentage of
    // its area) contributes its min-content contribution; otherwise the one
    // its minimum size gives.
    // A content keyword (`min-content`, `max-content`,
    // `fit-content`) is not `auto` either.
    let content_keyword = match s.axis {
        Axis::Column => bounds.keyword.width,
        Axis::Row => bounds.keyword.height,
    };
    let definite_preferred = matches!(preferred, Length::Points(_)) || content_keyword;
    // A baseline-aligned item needs its shim on top (§10.4). The
    // shim counts as one more margin: it is part of every contribution, and
    // the fixed maxima of the spanned tracks clamp the content under it,
    // down to the padding and border and no further (as Chrome does, and
    // the web-platform test `grid-minimum-contribution-baseline-shim`).
    let shim = match s.axis {
        Axis::Row if item.baseline_aligned => item.baseline_shim,
        _ => 0.0,
    };
    let outer = margin_axis + shim;
    let minimum = match min_size {
        _ if definite_preferred => min_content + shim,
        Some(min) => min.max(pb) + outer,
        None if content_based => {
            let suggestion = specified.unwrap_or(min_content - margin_axis);
            let mut value = clamp(suggestion, None, max_size);
            if let Some(cap) = fixed_cap {
                value = value.min((cap - outer).max(0.0));
            }
            value.max(pb) + outer
        }
        None => pb + outer,
    };
    let (min_content, max_content) = (min_content + shim, max_content + shim);
    item.min_content = Some(min_content);
    item.max_content = Some(max_content);
    item.minimum = Some(minimum);
    Ok((min_content, max_content, minimum))
}

/// Baseline shims of the items (§10.4). Items that align
/// `baseline`, span one row and have no auto block margins share, per row,
/// the largest ascent (top margin plus first baseline, measured at the
/// column width); each one's shim is what it must move down. Everyone else
/// gets zero.
fn baseline_shims(
    tree: &mut LayoutTree,
    items: &mut [Item],
    columns: &[Track],
    gap_c: f32,
    container: &NodeStyle,
    dir: Direction,
    inner_width: f32,
) -> Result<(), LayoutError> {
    let mut ascents: Vec<Option<f32>> = vec![None; items.len()];
    let mut row_ascent: Vec<(usize, f32)> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if item.row.1 != item.row.0 + 1 {
            continue;
        }
        let st = tree.shared_style(item.id)?;
        if align_of(&st, container.align_items) != AlignItems::Baseline {
            continue;
        }
        let item_dir = resolve_direction(st.direction, dir);
        let area_w = span_size(columns, item.column, gap_c);
        hand_down_subgrid(tree, item, Some(columns), gap_c, None, 0.0)?;
        let parent = Size::new(Some(area_w), None);
        let margins = resolve_margins(&st, item_dir, Some(area_w));
        if margins.auto_top || margins.auto_bottom {
            continue;
        }
        let m = margins.sides;
        let bounds = Bounds::of(&st, item_dir, Size::new(Some(area_w), Some(inner_width)));
        let justify = justify_self(&st, container.justify_items, item_dir == dir);
        let stretch_w = justify == AlignItems::Stretch
            && bounds.size.width.is_none()
            && !bounds.keyword.width
            && st.aspect_ratio.is_none()
            && !margins.auto_left
            && !margins.auto_right;
        let room = (area_w - m.horizontal()).max(0.0);
        let width_known = stretch_w.then(|| bounds.clamp_width(room));
        let size = compute(
            tree,
            item.id,
            Size::new(width_known, None),
            parent,
            Size::new(AvailableSpace::Definite(room), AvailableSpace::MaxContent),
            false,
            item_dir,
        )?;
        // The baseline needs the subtree laid out at that size.
        compute(
            tree,
            item.id,
            Size::new(Some(size.width), Some(size.height)),
            parent,
            Size::new(
                AvailableSpace::Definite(size.width),
                AvailableSpace::Definite(size.height),
            ),
            true,
            item_dir,
        )?;
        tree.set_layout(
            item.id,
            Layout {
                x: 0.0,
                y: 0.0,
                width: size.width,
                height: size.height,
            },
        )?;
        let ascent = m.top + first_baseline(tree, item.id)?;
        if let Some(slot) = ascents.get_mut(i) {
            *slot = Some(ascent);
        }
        match row_ascent.iter_mut().find(|(r, _)| *r == item.row.0) {
            Some((_, a)) => *a = a.max(ascent),
            None => row_ascent.push((item.row.0, ascent)),
        }
    }
    for (item, ascent) in items.iter_mut().zip(ascents) {
        item.baseline_aligned = ascent.is_some();
        item.baseline_shim = match ascent {
            Some(a) => row_ascent
                .iter()
                .find(|(r, _)| *r == item.row.0)
                .map_or(0.0, |(_, row)| (row - a).max(0.0)),
            None => 0.0,
        };
    }
    Ok(())
}

/// The explicit tracks of a subgrid axis: the parent's spanned
/// sizes, fixed, with the names the subgrid declares (padded to one list
/// per line).
fn subgrid_tracks(sizes: &[f32], names: &[Vec<GridName>]) -> ExplicitTracks {
    let mut lines: Vec<Vec<GridName>> = names.to_vec();
    lines.resize(sizes.len() + 1, Vec::new());
    lines.truncate(sizes.len() + 1);
    ExplicitTracks {
        sizes: sizes
            .iter()
            .map(|s| TrackSize::points(s.max(0.0)))
            .collect(),
        fit: vec![false; sizes.len()],
        names: lines,
    }
}

/// Hands `item` the tracks it spans on each axis when it is a grid
/// whose template asks for `subgrid` there (`None` clears the axis, so a
/// stale pass is never reused).
fn hand_down_subgrid(
    tree: &mut LayoutTree,
    item: &Item,
    columns: Option<&[Track]>,
    gap_c: f32,
    rows: Option<&[Track]>,
    gap_r: f32,
) -> Result<(), LayoutError> {
    let (sub_c, sub_r) = match tree.grid_template(item.id)? {
        Some(t) => (t.is_subgrid_columns(), t.is_subgrid_rows()),
        None => return Ok(()),
    };
    if !sub_c && !sub_r {
        return Ok(());
    }
    let spanned = |tracks: &[Track], range: (usize, usize)| -> Vec<f32> {
        tracks
            .get(range.0..range.1)
            .unwrap_or_default()
            .iter()
            .map(|t| if t.collapsed { 0.0 } else { t.base })
            .collect()
    };
    if sub_c {
        let handed = columns.map(|c| (spanned(c, item.column), gap_c));
        tree.set_subgrid_tracks(item.id, false, handed)?;
    }
    if sub_r {
        let handed = rows.map(|r| (spanned(r, item.row), gap_r));
        tree.set_subgrid_tracks(item.id, true, handed)?;
    }
    Ok(())
}

fn other_axis(axis: Axis) -> Axis {
    match axis {
        Axis::Column => Axis::Row,
        Axis::Row => Axis::Column,
    }
}

/// What a §11.5 sub-step grows, and for which contribution (it decides where
/// space goes past the limits, §11.5.1 2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accommodate {
    /// Base sizes, for minimum contributions.
    Minimum,
    /// Base sizes, for min-content contributions.
    MinContent,
    /// Base sizes, for max-content contributions.
    MaxContent,
    /// Growth limits, for min-content contributions.
    IntrinsicLimit,
    /// Growth limits, for max-content contributions.
    MaxContentLimit,
}

impl Accommodate {
    fn limits(self) -> bool {
        matches!(self, Self::IntrinsicLimit | Self::MaxContentLimit)
    }
}

fn has_intrinsic_max(t: &Track) -> bool {
    matches!(
        t.size.max,
        MaxTrack::MinContent | MaxTrack::MaxContent | MaxTrack::Auto | MaxTrack::FitContent(_)
    )
}

fn has_max_content_max(t: &Track) -> bool {
    matches!(
        t.size.max,
        MaxTrack::MaxContent | MaxTrack::Auto | MaxTrack::FitContent(_)
    )
}

/// The `fit-content()` argument of a track, when it has one that resolves.
fn fit_content_cap(t: &Track, basis: Option<f32>) -> Option<f32> {
    match t.size.max {
        MaxTrack::FitContent(limit) => limit.resolve(basis.unwrap_or(f32::NAN)),
        _ => None,
    }
}

/// The size a step grows: the base size, or the growth limit (the base size
/// when the limit is still infinite).
fn affected_size(t: &Track, kind: Accommodate) -> f32 {
    if kind.limits() && t.limit.is_finite() {
        t.limit
    } else {
        t.base
    }
}

/// Buffers reused across the items and steps of §11.5, so sizing a grid
/// allocates per grid, not per item.
#[derive(Default)]
struct Scratch {
    affected: Vec<usize>,
    incurred: Vec<f32>,
    open: Vec<usize>,
    next: Vec<usize>,
    planned: Vec<f32>,
    touched: Vec<bool>,
}

/// §11.5.1 for one item: the increase each of `affected` takes (into
/// `incurred`, by position) so the spanned tracks fit `size`. Space goes
/// equally (or by flex factor), first up to each track's limit, then past
/// it to the tracks the step allows.
#[allow(clippy::too_many_arguments)]
fn item_increase(
    tracks: &[Track],
    range: (usize, usize),
    affected: &[usize],
    size: f32,
    gap: f32,
    kind: Accommodate,
    by_flex: bool,
    basis: Option<f32>,
    incurred: &mut Vec<f32>,
    open: &mut Vec<usize>,
    next: &mut Vec<usize>,
) {
    incurred.clear();
    incurred.resize(affected.len(), 0.0);
    let spanned = tracks.get(range.0..range.1).unwrap_or_default();
    let visible = spanned.iter().filter(|t| !t.collapsed).count();
    let current: f32 = spanned
        .iter()
        .filter(|t| !t.collapsed)
        .map(|t| affected_size(t, kind))
        .sum::<f32>()
        + gap * visible.saturating_sub(1) as f32;
    let mut space = (size - current).max(0.0);
    if space <= 0.0 || affected.is_empty() {
        return;
    }
    // Room up to the limit (2.1) and past it (2.2), for track `i` that has
    // already taken `inc`.
    let up_to_limit = |t: &Track, inc: f32| -> f32 {
        if kind.limits() {
            if t.infinitely_growable || t.limit.is_infinite() {
                f32::INFINITY
            } else {
                t.limit - affected_size(t, kind) - inc
            }
        } else {
            t.limit - t.base - inc
        }
    };
    // fit-content() tracks stop at their argument when growing for
    // max-content contributions.
    let past_limit = |t: &Track, inc: f32| -> f32 {
        match (kind, fit_content_cap(t, basis)) {
            (Accommodate::MaxContent | Accommodate::MaxContentLimit, Some(cap)) => {
                cap - affected_size(t, kind) - inc
            }
            _ => f32::INFINITY,
        }
    };
    // One track (the usual case): the same steps, with nothing to share.
    if let ([i], Some(slot)) = (affected, incurred.first_mut()) {
        let Some(t) = tracks.get(*i) else { return };
        let first = space.min(up_to_limit(t, 0.0).max(0.0));
        space -= first;
        let second = if space > 1e-4 {
            space.min(past_limit(t, first).max(0.0))
        } else {
            0.0
        };
        *slot = first + second;
        return;
    }
    let weight = |t: &Track| {
        if by_flex {
            t.flex().unwrap_or(0.0)
        } else {
            1.0
        }
    };
    let by_flex = by_flex
        && affected
            .iter()
            .filter_map(|&i| tracks.get(i))
            .map(weight)
            .sum::<f32>()
            > 0.0;
    let weight = |t: &Track| if by_flex { weight(t) } else { 1.0 };
    // Shares `space` over the open slots, each up to its room.
    let share = |space: &mut f32,
                 open: &mut Vec<usize>,
                 next: &mut Vec<usize>,
                 room: &dyn Fn(&Track, f32) -> f32,
                 incurred: &mut [f32]| {
        while *space > 1e-4 && !open.is_empty() {
            let total: f32 = open
                .iter()
                .filter_map(|&k| affected.get(k).and_then(|&i| tracks.get(i)))
                .map(weight)
                .sum();
            if total <= 0.0 {
                break;
            }
            let mut given = 0.0;
            next.clear();
            for &k in open.iter() {
                let (Some(t), Some(slot)) = (
                    affected.get(k).and_then(|&i| tracks.get(i)),
                    incurred.get_mut(k),
                ) else {
                    continue;
                };
                let want = *space * weight(t) / total;
                let left = room(t, *slot).max(0.0);
                let add = want.min(left);
                *slot += add;
                given += add;
                if left > want + 1e-4 {
                    next.push(k);
                }
            }
            *space -= given;
            if given <= 1e-6 {
                break;
            }
            std::mem::swap(open, next);
        }
    };
    // 2.1: up to the limits.
    open.clear();
    open.extend(0..affected.len());
    share(&mut space, open, next, &up_to_limit, incurred);
    // 2.2: past the limits, to the tracks this step allows.
    if space > 1e-4 {
        let allowed: fn(&Track) -> bool = match kind {
            Accommodate::Minimum | Accommodate::MinContent => has_intrinsic_max,
            Accommodate::MaxContent => has_max_content_max,
            Accommodate::IntrinsicLimit | Accommodate::MaxContentLimit => |_| false,
        };
        open.clear();
        open.extend((0..affected.len()).filter(|&k| {
            affected
                .get(k)
                .and_then(|&i| tracks.get(i))
                .is_some_and(allowed)
        }));
        if open.is_empty() {
            open.extend(0..affected.len());
        }
        share(&mut space, open, next, &past_limit, incurred);
    }
}

/// §11.5 3 (or 4, with `flex`): the sub-steps for one group of items.
fn resolve_intrinsic(
    tree: &mut LayoutTree,
    tracks: &mut [Track],
    items: &mut [Item],
    group: &[usize],
    s: &Sizing,
    flex: bool,
) -> Result<(), LayoutError> {
    // (which tracks, what to grow, which contribution)
    type Pick = fn(&Track, &Sizing) -> bool;
    let steps: [(Pick, Accommodate, u8); 6] = [
        // 3.1 intrinsic minimums.
        (
            |t, s| fixed_min(t.size.min, s.basis).is_none(),
            Accommodate::Minimum,
            0,
        ),
        // 3.2 content-based minimums.
        (
            |t, _| matches!(t.size.min, MinTrack::MinContent | MinTrack::MaxContent),
            Accommodate::MinContent,
            1,
        ),
        // 3.3 max-content minimums, under a max-content constraint.
        (
            |t, s| {
                s.space == Space::MaxContent
                    && (t.size.min == MinTrack::MaxContent
                        || (t.size.min == MinTrack::Auto
                            && !matches!(
                                t.size.max,
                                MaxTrack::MinContent | MaxTrack::FitContent(_)
                            )))
            },
            Accommodate::MaxContent,
            2,
        ),
        // 3.3 max-content minimums, always.
        (
            |t, _| t.size.min == MinTrack::MaxContent,
            Accommodate::MaxContent,
            3,
        ),
        // 3.5 intrinsic maximums.
        (|t, _| has_intrinsic_max(t), Accommodate::IntrinsicLimit, 1),
        // 3.6 max-content maximums.
        (
            |t, _| has_max_content_max(t),
            Accommodate::MaxContentLimit,
            3,
        ),
    ];
    // The size an item asks for in a step, from its contributions and the
    // cap of the tracks it spans.
    let step_size = |contribution: u8, min_c: f32, max_c: f32, minimum: f32, cap: Option<f32>| {
        // Limited contributions: capped by the fixed maxima (or fit-content
        // arguments) of the spanned tracks, floored by the minimum one.
        let limited = |c: f32| cap.map_or(c, |cap| c.min(cap)).max(minimum);
        match contribution {
            // 3.1: the minimum contribution, also under a content
            // constraint. The specification asks for the limited min-content
            // contribution there; Chrome keeps the minimum one, and so do we.
            0 => minimum,
            1 => min_c,
            2 => limited(max_c),
            _ => max_c,
        }
    };
    let mut sc = Scratch::default();
    // Items that each span one track (the usual case): a track grows by the
    // increase of its largest request, which is what sharing per item gives
    // with one track, as the increase only grows with the size asked for.
    // Contributions are taken once, for the items of intrinsic tracks.
    // With one track, sharing by flex factor gives it everything too, so
    // items in a flexible track (§11.5 4) take this path as well.
    let single: Option<Vec<(usize, f32, f32, f32)>> = if group.iter().any(|&i| {
        items
            .get(i)
            .is_none_or(|it| it.range(s.axis).1 != it.range(s.axis).0 + 1)
    }) {
        None
    } else {
        let mut list = Vec::with_capacity(group.len());
        for &index in group {
            let Some(item) = items.get_mut(index) else {
                continue;
            };
            let t = item.range(s.axis).0;
            let intrinsic = tracks.get(t).is_some_and(|track| {
                !track.collapsed
                    && (fixed_min(track.size.min, s.basis).is_none() || has_intrinsic_max(track))
            });
            if intrinsic {
                let (min_c, max_c, minimum) = contributions(tree, item, s, tracks)?;
                list.push((t, min_c, max_c, minimum));
            }
        }
        Some(list)
    };
    for (step, (pick, kind, contribution)) in steps.into_iter().enumerate() {
        if flex && kind.limits() {
            continue;
        }
        sc.planned.clear();
        sc.planned.resize(tracks.len(), 0.0);
        sc.touched.clear();
        sc.touched.resize(tracks.len(), false);
        if let Some(list) = &single {
            // The largest request per track, then one increase per track.
            let best = &mut sc.planned;
            best.fill(f32::NEG_INFINITY);
            for &(t, min_c, max_c, minimum) in list {
                let Some(track) = tracks.get(t) else { continue };
                if !pick(track, s) || (flex && track.flex().is_none()) {
                    continue;
                }
                let cap =
                    fit_content_cap(track, s.basis).or_else(|| fixed_max(track.size.max, s.basis));
                let size = step_size(contribution, min_c, max_c, minimum, cap);
                if let Some(b) = best.get_mut(t) {
                    *b = b.max(size);
                }
            }
            for t in 0..tracks.len() {
                let size = sc.planned.get(t).copied().unwrap_or(f32::NEG_INFINITY);
                if size == f32::NEG_INFINITY {
                    if let Some(p) = sc.planned.get_mut(t) {
                        *p = 0.0;
                    }
                    continue;
                }
                item_increase(
                    tracks,
                    (t, t + 1),
                    &[t],
                    size,
                    s.gap,
                    kind,
                    false,
                    s.basis,
                    &mut sc.incurred,
                    &mut sc.open,
                    &mut sc.next,
                );
                let inc = sc.incurred.first().copied().unwrap_or(0.0);
                if let (Some(p), Some(hit)) = (sc.planned.get_mut(t), sc.touched.get_mut(t)) {
                    *p = inc;
                    *hit = true;
                }
            }
        }
        for &index in group.iter().filter(|_| single.is_none()) {
            let Some(item) = items.get_mut(index) else {
                continue;
            };
            let range = item.range(s.axis);
            sc.affected.clear();
            sc.affected.extend((range.0..range.1).filter(|&i| {
                tracks
                    .get(i)
                    .is_some_and(|t| !t.collapsed && pick(t, s) && (!flex || t.flex().is_some()))
            }));
            if sc.affected.is_empty() {
                continue;
            }
            let (min_c, max_c, minimum) = contributions(tree, item, s, tracks)?;
            let spanned = tracks.get(range.0..range.1).unwrap_or_default();
            let cap: Option<f32> = spanned
                .iter()
                .map(|t| fit_content_cap(t, s.basis).or_else(|| fixed_max(t.size.max, s.basis)))
                .sum::<Option<f32>>()
                .map(|sum| sum + s.gap * spanned.len().saturating_sub(1) as f32);
            let size = step_size(contribution, min_c, max_c, minimum, cap);
            item_increase(
                tracks,
                range,
                &sc.affected,
                size,
                s.gap,
                kind,
                flex,
                s.basis,
                &mut sc.incurred,
                &mut sc.open,
                &mut sc.next,
            );
            for (&i, &inc) in sc.affected.iter().zip(&sc.incurred) {
                if let (Some(p), Some(t)) = (sc.planned.get_mut(i), sc.touched.get_mut(i)) {
                    *p = p.max(inc);
                    *t = true;
                }
            }
        }
        // Update the affected sizes.
        for ((t, &p), &hit) in tracks.iter_mut().zip(&sc.planned).zip(&sc.touched) {
            // An infinite limit of a track the items spanned becomes finite even
            // with no increase (§11.5.1 3).
            if !hit || (p <= 0.0 && !(kind.limits() && t.limit.is_infinite())) {
                continue;
            }
            if kind.limits() {
                if t.limit.is_infinite() {
                    t.limit = t.base + p;
                    // 3.5: a limit that just became finite may still grow
                    // freely in 3.6.
                    t.infinitely_growable = kind == Accommodate::IntrinsicLimit;
                } else {
                    t.limit += p;
                }
            } else {
                t.base += p;
            }
        }
        if kind == Accommodate::MaxContentLimit {
            for t in tracks.iter_mut() {
                t.infinitely_growable = false;
            }
        }
        // 3.4: a growth limit below the base size rises to it.
        if step >= 3 {
            for t in tracks.iter_mut() {
                if t.limit < t.base {
                    t.limit = t.base;
                }
            }
        }
    }
    Ok(())
}

/// `size` with percentages that cannot resolve (no `basis`) as `auto`.
fn without_unresolved_percent(size: TrackSize, basis: Option<f32>) -> TrackSize {
    if basis.is_some() {
        return size;
    }
    TrackSize {
        min: match size.min {
            MinTrack::Percent(_) => MinTrack::Auto,
            other => other,
        },
        max: match size.max {
            MaxTrack::Percent(_) => MaxTrack::Auto,
            other => other,
        },
    }
}

/// Whether an item's inline size can follow its row sizes (§12.1 step 3).
fn depends_on_rows(style: &NodeStyle) -> bool {
    style.aspect_ratio.is_some()
        || [
            style.size.height,
            style.min_size.height,
            style.max_size.height,
        ]
        .iter()
        .any(|l| matches!(l, Length::Percent(_)))
}

/// §11: sizes the tracks of one axis.
fn size_tracks(
    tree: &mut LayoutTree,
    tracks: &mut [Track],
    items: &mut [Item],
    s: &Sizing,
) -> Result<(), LayoutError> {
    // §11.4: initialize. A percentage with no size to resolve against is
    // `auto` (§7.2.1).
    for t in tracks.iter_mut() {
        t.size = without_unresolved_percent(t.spec, s.basis);
        if t.collapsed {
            t.base = 0.0;
            t.limit = 0.0;
            continue;
        }
        t.base = fixed_min(t.size.min, s.basis).unwrap_or(0.0);
        t.limit = match t.size.max {
            MaxTrack::Points(_) | MaxTrack::Percent(_) => {
                fixed_max(t.size.max, s.basis).unwrap_or(f32::INFINITY)
            }
            _ => f32::INFINITY,
        };
        if t.limit < t.base {
            t.limit = t.base;
        }
    }
    // §11.5: intrinsic sizes. Items that do not cross a flexible track go
    // by span, smallest first; those that do go last, all together, and
    // grow only the flexible tracks.
    let spans_flex = |item: &Item, tracks: &[Track]| {
        let r = item.range(s.axis);
        tracks
            .get(r.0..r.1)
            .unwrap_or_default()
            .iter()
            .any(|t| t.flex().is_some())
    };
    let max_span = items
        .iter()
        .map(|i| i.range(s.axis).1 - i.range(s.axis).0)
        .max()
        .unwrap_or(0);
    for span in 1..=max_span {
        let group: Vec<usize> = (0..items.len())
            .filter(|&i| {
                items.get(i).is_some_and(|it| {
                    let r = it.range(s.axis);
                    r.1 - r.0 == span && !spans_flex(it, tracks)
                })
            })
            .collect();
        if !group.is_empty() {
            resolve_intrinsic(tree, tracks, items, &group, s, false)?;
        }
    }
    let flex_group: Vec<usize> = (0..items.len())
        .filter(|&i| items.get(i).is_some_and(|it| spans_flex(it, tracks)))
        .collect();
    if !flex_group.is_empty() {
        resolve_intrinsic(tree, tracks, items, &flex_group, s, true)?;
    }
    // §11.5 5: limits still infinite become the base sizes.
    for t in tracks.iter_mut() {
        if t.limit.is_infinite() {
            t.limit = t.base;
        }
        // fit-content(): the growth limit stops at the argument.
        if let MaxTrack::FitContent(limit) = t.size.max {
            if let Some(cap) = limit.resolve(s.basis.unwrap_or(f32::NAN)) {
                t.limit = t.limit.min(cap).max(t.base);
            }
        }
        t.infinitely_growable = false;
    }

    // §11.6: maximize tracks.
    let gaps = s.gap
        * tracks
            .iter()
            .filter(|t| !t.collapsed)
            .count()
            .saturating_sub(1) as f32;
    match s.space {
        Space::MaxContent | Space::Indefinite => {
            for t in tracks.iter_mut() {
                t.base = t.limit;
            }
        }
        Space::Definite(inner) => {
            let used: f32 = tracks.iter().map(|t| t.base).sum::<f32>() + gaps;
            let mut free = inner - used;
            let mut open: Vec<usize> = (0..tracks.len())
                .filter(|&i| {
                    tracks
                        .get(i)
                        .is_some_and(|t| t.limit > t.base && !t.collapsed)
                })
                .collect();
            while free > 0.001 && !open.is_empty() {
                let share = free / open.len() as f32;
                let mut next = Vec::new();
                for &i in &open {
                    if let Some(t) = tracks.get_mut(i) {
                        let add = share.min(t.limit - t.base);
                        t.base += add;
                        free -= add;
                        if t.limit > t.base + 0.0001 {
                            next.push(i);
                        }
                    }
                }
                open = next;
            }
        }
        Space::MinContent => {}
    }

    // §11.7: flexible tracks.
    let flex_total: f32 = tracks.iter().filter_map(Track::flex).sum();
    if flex_total > 0.0 && s.space != Space::MinContent {
        let fr = match s.space {
            Space::Definite(inner) => find_fr_size(tracks, inner - gaps),
            _ => {
                // Indefinite: the largest fr each flex track or item needs.
                let mut fr = 0.0_f32;
                for t in tracks.iter() {
                    if let Some(f) = t.flex() {
                        fr = fr.max(if f > 1.0 { t.base / f } else { t.base });
                    }
                }
                for index in 0..items.len() {
                    let Some(item) = items.get_mut(index) else {
                        continue;
                    };
                    if !spans_flex(item, tracks) {
                        continue;
                    }
                    let range = item.range(s.axis);
                    let (_, max_c, _) = contributions(tree, item, s, tracks)?;
                    let gaps = s.gap * (range.1 - range.0).saturating_sub(1) as f32;
                    let slice = tracks.get(range.0..range.1).unwrap_or_default();
                    fr = fr.max(find_fr_size(slice, max_c - gaps));
                }
                fr
            }
        };
        for t in tracks.iter_mut() {
            if let Some(f) = t.flex() {
                t.base = t.base.max(fr * f);
            }
        }
    }
    Ok(())
}

/// §11.7.1: the size of one `fr` for `space`.
fn find_fr_size(tracks: &[Track], space: f32) -> f32 {
    let mut inflexible = vec![false; tracks.len()];
    for _ in 0..=tracks.len() {
        let leftover: f32 = space
            - tracks
                .iter()
                .zip(&inflexible)
                .filter(|(t, inf)| t.flex().is_none() || **inf)
                .map(|(t, _)| t.base)
                .sum::<f32>();
        let flex_sum: f32 = tracks
            .iter()
            .zip(&inflexible)
            .filter(|(_, inf)| !**inf)
            .filter_map(|(t, _)| t.flex())
            .sum::<f32>()
            .max(1.0);
        let fr = (leftover / flex_sum).max(0.0);
        let mut changed = false;
        for (t, inf) in tracks.iter().zip(inflexible.iter_mut()) {
            if let Some(f) = t.flex() {
                if !*inf && f * fr < t.base {
                    *inf = true;
                    changed = true;
                }
            }
        }
        if !changed {
            return fr;
        }
    }
    0.0
}

/// §11.8: stretches `auto` tracks into the free space (`normal`/`stretch`
/// content distribution).
fn stretch_auto_tracks(tracks: &mut [Track], inner: f32, gap: f32) {
    let gaps = gap
        * tracks
            .iter()
            .filter(|t| !t.collapsed)
            .count()
            .saturating_sub(1) as f32;
    let used: f32 = tracks.iter().map(|t| t.base).sum::<f32>() + gaps;
    let free = inner - used;
    let auto: Vec<usize> = (0..tracks.len())
        .filter(|&i| {
            tracks
                .get(i)
                .is_some_and(|t| t.size.max == MaxTrack::Auto && !t.collapsed)
        })
        .collect();
    if free > 0.0 && !auto.is_empty() {
        let share = free / auto.len() as f32;
        for i in auto {
            if let Some(t) = tracks.get_mut(i) {
                t.base += share;
            }
        }
    }
}

/// Start offsets of the tracks (content box), after content distribution.
fn track_offsets(
    tracks: &[Track],
    inner: f32,
    gap: f32,
    distribution: Distribution,
    safe: bool,
) -> Vec<f32> {
    let visible = tracks.iter().filter(|t| !t.collapsed).count();
    let used: f32 =
        tracks.iter().map(|t| t.base).sum::<f32>() + gap * visible.saturating_sub(1) as f32;
    let free = inner - used;
    let n = visible as f32;
    // `safe` keeps overflowing tracks at the start.
    let distribution = if safe && free < 0.0 {
        Distribution::Start
    } else {
        distribution
    };
    let (leading, between) = match distribution {
        Distribution::Start | Distribution::Stretch => (0.0, 0.0),
        Distribution::End => (free, 0.0),
        Distribution::Center => (free / 2.0, 0.0),
        Distribution::SpaceBetween if free > 0.0 && n > 1.0 => (0.0, free / (n - 1.0)),
        Distribution::SpaceBetween => (0.0, 0.0),
        Distribution::SpaceAround if free > 0.0 && n > 0.0 => (free / n / 2.0, free / n),
        Distribution::SpaceEvenly if free > 0.0 => (free / (n + 1.0), free / (n + 1.0)),
        // With no room left, Chrome packs the tracks at the start.
        Distribution::SpaceAround | Distribution::SpaceEvenly => (0.0, 0.0),
    };
    let mut offsets = Vec::with_capacity(tracks.len() + 1);
    let mut pos = leading;
    let mut first = true;
    for t in tracks {
        if t.collapsed {
            offsets.push(pos);
            continue;
        }
        if !first {
            pos += gap + between;
        }
        first = false;
        offsets.push(pos);
        pos += t.base;
    }
    offsets.push(pos);
    offsets
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Distribution {
    Start,
    End,
    Center,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

fn from_justify(j: JustifyContent) -> Distribution {
    match j {
        JustifyContent::Stretch | JustifyContent::FlexStart => Distribution::Start,
        JustifyContent::FlexEnd => Distribution::End,
        JustifyContent::Center => Distribution::Center,
        JustifyContent::SpaceBetween => Distribution::SpaceBetween,
        JustifyContent::SpaceAround => Distribution::SpaceAround,
        JustifyContent::SpaceEvenly => Distribution::SpaceEvenly,
    }
}

fn from_align(a: AlignContent) -> Distribution {
    match a {
        AlignContent::FlexStart => Distribution::Start,
        AlignContent::FlexEnd => Distribution::End,
        AlignContent::Center => Distribution::Center,
        AlignContent::Stretch => Distribution::Stretch,
        AlignContent::SpaceBetween => Distribution::SpaceBetween,
        AlignContent::SpaceAround => Distribution::SpaceAround,
        AlignContent::SpaceEvenly => Distribution::SpaceEvenly,
    }
}

/// What the phases of [`grid_container`] share: the container and the
/// question asked of it.
struct GridPass<'a> {
    style: &'a NodeStyle,
    dir: Direction,
    bounds: &'a Bounds,
    known: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    /// The content-box size, on the axes where the size is imposed.
    inner: Size<Option<f32>>,
    /// Padding plus border: horizontal and vertical.
    pb: (f32, f32),
}

/// The tracks of both axes and what the placement of the items found.
struct GridTracks {
    columns: Vec<Track>,
    rows: Vec<Track>,
    explicit_c: ExplicitTracks,
    explicit_r: ExplicitTracks,
    /// Implicit tracks before the explicit grid.
    before: (usize, usize),
}

/// The size the grid got, and the gaps resolved against it.
struct GridSize {
    width: f32,
    inner_width: f32,
    height: f32,
    inner_height: f32,
    gap_col: f32,
    gap_row: f32,
}

/// The gaps of a grid while its size is being found: a percentage of an
/// `auto` size counts as zero. A subgrid axis takes its parent's gap.
fn grid_gaps(
    pass: &GridPass,
    gap_base: Size<Option<f32>>,
    subgrid: (Option<f32>, Option<f32>),
) -> (f32, f32) {
    let gap = |length: Length, base: Option<f32>, pb: f32| {
        length
            .resolve(base.map(|b| (b - pb).max(0.0)).unwrap_or(f32::NAN))
            .unwrap_or(0.0)
            .max(0.0)
    };
    let gap_col = gap(pass.style.gap.column, gap_base.width, pass.pb.0);
    let gap_row = gap(pass.style.gap.row, gap_base.height, pass.pb.1);
    (subgrid.0.unwrap_or(gap_col), subgrid.1.unwrap_or(gap_row))
}

/// The in-flow children as grid items, not placed yet. With `perform`, a
/// `display: none` child has its subtree zeroed.
fn grid_items(
    tree: &mut LayoutTree,
    children: &[NodeId],
    perform: bool,
) -> Result<Vec<Item>, LayoutError> {
    let mut items: Vec<Item> = Vec::with_capacity(children.len());
    for &child in children {
        let child_style = tree.shared_style(child)?;
        if child_style.display == Display::None {
            if perform {
                zero_subtree(tree, child)?;
            }
            continue;
        }
        if child_style.position_type == PositionType::Absolute {
            continue;
        }
        items.push(Item {
            id: child,
            grid_row: child_style.rare.grid_row,
            grid_column: child_style.rare.grid_column,
            column: (0, 1),
            row: (0, 1),
            min_content: None,
            max_content: None,
            minimum: None,
            baseline_shim: 0.0,
            baseline_aligned: false,
        });
    }
    Ok(items)
}

/// Builds the explicit and implicit tracks of both axes and places the
/// items in them. `subgrid` holds the sizes a subgrid axis takes from its
/// parent.
fn grid_tracks(
    pass: &GridPass,
    template: &GridTemplate,
    items: &mut [Item],
    subgrid: (Option<&[f32]>, Option<&[f32]>),
    gaps: (f32, f32),
) -> GridTracks {
    let (bounds, (pb_h, pb_v)) = (pass.bounds, pass.pb);
    let inner_max_w = bounds.max.width.map(|m| (m - pb_h).max(0.0));
    let inner_max_h = bounds.max.height.map(|m| (m - pb_v).max(0.0));
    let inner_min_w = bounds.min.width.map(|m| (m - pb_h).max(0.0));
    let inner_min_h = bounds.min.height.map(|m| (m - pb_v).max(0.0));
    let mut explicit_c = match subgrid.0 {
        Some(sizes) => subgrid_tracks(sizes, GridTemplate::subgrid_names(&template.columns)),
        None => explicit_tracks(
            &template.columns,
            pass.inner.width,
            inner_max_w,
            inner_min_w,
            gaps.0,
        ),
    };
    let mut explicit_r = match subgrid.1 {
        Some(sizes) => subgrid_tracks(sizes, GridTemplate::subgrid_names(&template.rows)),
        None => explicit_tracks(
            &template.rows,
            pass.inner.height,
            inner_max_h,
            inner_min_h,
            gaps.1,
        ),
    };
    add_areas(
        &mut explicit_c,
        &template.areas,
        |a| a.columns,
        &template.auto_columns,
    );
    add_areas(
        &mut explicit_r,
        &template.areas,
        |a| a.rows,
        &template.auto_rows,
    );
    let (explicit_cols, fit_cols) = (&explicit_c.sizes, &explicit_c.fit);
    let (explicit_rows, fit_rows) = (&explicit_r.sizes, &explicit_r.fit);
    let (before_c, count_c, before_r, count_r) = place_items(
        items,
        template,
        explicit_cols.len(),
        explicit_rows.len(),
        (&explicit_c.names, &explicit_r.names),
    );
    let (mut columns, fits_c) = build_tracks(
        explicit_cols,
        fit_cols,
        &template.auto_columns,
        before_c,
        count_c.max(explicit_cols.len() + before_c),
    );
    let (mut rows, fits_r) = build_tracks(
        explicit_rows,
        fit_rows,
        &template.auto_rows,
        before_r,
        count_r.max(explicit_rows.len() + before_r),
    );
    // auto-fit: repeated tracks with no item collapse.
    for (i, (t, fit)) in columns.iter_mut().zip(&fits_c).enumerate() {
        t.collapsed = *fit && !items.iter().any(|it| it.column.0 <= i && i < it.column.1);
    }
    for (i, (t, fit)) in rows.iter_mut().zip(&fits_r).enumerate() {
        t.collapsed = *fit && !items.iter().any(|it| it.row.0 <= i && i < it.row.1);
    }
    GridTracks {
        columns,
        rows,
        explicit_c,
        explicit_r,
        before: (before_c, before_r),
    }
}

/// Forgets what the items contributed to the last track sizing.
fn reset_contributions(items: &mut [Item]) {
    for it in items.iter_mut() {
        it.min_content = None;
        it.max_content = None;
        it.minimum = None;
    }
}

/// The sum of the track sizes and the gaps between the visible ones.
fn content_size(tracks: &[Track], gap: f32) -> f32 {
    let visible = tracks.iter().filter(|t| !t.collapsed).count();
    tracks.iter().map(|t| t.base).sum::<f32>() + gap * visible.saturating_sub(1) as f32
}

/// Sizes the columns under `width`: the space and the size percentages
/// resolve against. `gaps` is (column, row); `other` holds the rows once
/// they are known.
fn size_columns(
    tree: &mut LayoutTree,
    pass: &GridPass,
    columns: &mut [Track],
    items: &mut [Item],
    width: (Space, Option<f32>),
    gaps: (f32, f32),
    other: Option<&[Track]>,
) -> Result<(), LayoutError> {
    reset_contributions(items);
    let (space, basis) = width;
    let sizing = Sizing {
        axis: Axis::Column,
        space,
        basis,
        gap: gaps.0,
        other,
        other_gap: gaps.1,
        dir: pass.dir,
        other_inner: pass.inner.height,
        justify_items: pass.style.justify_items,
    };
    size_tracks(tree, columns, items, &sizing)
}

/// The width of the grid once its columns are sized under the available
/// space: the imposed one, else the max-content width, or the space when
/// it is smaller (but never below the min-content width).
fn grid_width(
    tree: &mut LayoutTree,
    pass: &GridPass,
    columns: &[Track],
    items: &mut [Item],
    gaps: (f32, f32),
    known_rows: Option<&[Track]>,
) -> Result<f32, LayoutError> {
    if let Some(w) = pass.known.width {
        return Ok(w);
    }
    let pb_h = pass.pb.0;
    let mut w = content_size(columns, gaps.0);
    if let AvailableSpace::Definite(room) = shrink_available(pass.available.width, pb_h) {
        if w > room {
            let mut min_cols = columns.to_vec();
            size_columns(
                tree,
                pass,
                &mut min_cols,
                items,
                (Space::MinContent, None),
                gaps,
                known_rows,
            )?;
            w = room.max(content_size(&min_cols, gaps.0));
        }
    }
    Ok(pass.bounds.clamp_width(w + pb_h))
}

/// Sizes the rows at the column widths and gives the grid's height with
/// the row gap resolved against it.
fn size_rows(
    tree: &mut LayoutTree,
    pass: &GridPass,
    tracks: &mut GridTracks,
    items: &mut [Item],
    inner_width: f32,
    gaps: (f32, f32),
) -> Result<(f32, f32), LayoutError> {
    let (style, inner_h, pb_v) = (pass.style, pass.inner.height, pass.pb.1);
    let (gap_c, gap_row) = gaps;
    let GridTracks { columns, rows, .. } = tracks;
    let sizing = |space: Space, basis: Option<f32>, gap: f32| Sizing {
        axis: Axis::Row,
        space,
        basis,
        gap,
        other: Some(columns.as_slice()),
        other_gap: gap_c,
        dir: pass.dir,
        other_inner: Some(inner_width),
        justify_items: style.justify_items,
    };
    // Rows of an `auto` height are never sized under a content constraint
    // (the block size follows from the layout).
    let row_space = match inner_h {
        Some(h) => Space::Definite(h),
        None => Space::Indefinite,
    };
    size_tracks(tree, rows, items, &sizing(row_space, inner_h, gap_row))?;
    let content_h = content_size(rows, gap_row);
    let height = match pass.known.height {
        Some(h) => h,
        None => pass.bounds.clamp_height(content_h + pb_v),
    };
    let inner_height = (height - pb_v).max(0.0);
    let gap_r = match inner_h {
        None => style.gap.row.resolve(inner_height).unwrap_or(gap_row),
        Some(_) => gap_row,
    };
    // Percentage rows count as `auto` while an `auto` height is found,
    // then resolve against it.
    let percent_rows = rows.iter().any(|t| {
        matches!(t.spec.min, MinTrack::Percent(_)) || matches!(t.spec.max, MaxTrack::Percent(_))
    });
    if inner_h.is_none()
        && ((inner_height - content_h).abs() > 0.001 || percent_rows || gap_r != gap_row)
    {
        // The height was clamped by min/max, or percentages now resolve:
        // size the rows in it (§11.7).
        reset_contributions(items);
        let space = Space::Definite(inner_height);
        size_tracks(tree, rows, items, &sizing(space, Some(inner_height), gap_r))?;
    }
    if style.align_content == AlignContent::Stretch {
        stretch_auto_tracks(rows, inner_height, gap_r);
    }
    Ok((height, gap_r))
}

/// Sizes the tracks and the grid (§12.1): columns, then rows; when an
/// item's width can depend on the rows (aspect ratio, percentage heights),
/// the columns are sized once more at the row sizes, then the rows.
#[inline(never)]
fn size_grid(
    tree: &mut LayoutTree,
    id: NodeId,
    pass: &GridPass,
    tracks: &mut GridTracks,
    items: &mut [Item],
    gaps: (f32, f32),
    perform: bool,
) -> Result<GridSize, LayoutError> {
    let (style, inner_w, pb_h) = (pass.style, pass.inner.width, pass.pb.0);
    let (gap_col, gap_row) = gaps;
    let column_space = match inner_w {
        Some(w) => Space::Definite(w),
        None => match pass.available.width {
            AvailableSpace::MinContent => Space::MinContent,
            _ => Space::MaxContent,
        },
    };
    let rows_matter = items
        .iter()
        .any(|it| tree.stored_style(it.id).is_ok_and(depends_on_rows));
    let mut known_rows: Option<Vec<Track>> = None;
    loop {
        let other = known_rows.as_deref();
        size_columns(
            tree,
            pass,
            &mut tracks.columns,
            items,
            (column_space, inner_w),
            gaps,
            other,
        )?;
        let width = grid_width(tree, pass, &tracks.columns, items, gaps, other)?;
        let inner_width = (width - pb_h).max(0.0);
        // Percentage gaps count as zero while an `auto` size is found, then
        // resolve against it.
        let gap_c = match inner_w {
            None => style.gap.column.resolve(inner_width).unwrap_or(gap_col),
            Some(_) => gap_col,
        };
        if inner_w.is_none() {
            // Lay the columns out again in the width the grid got.
            size_columns(
                tree,
                pass,
                &mut tracks.columns,
                items,
                (Space::Definite(inner_width), Some(inner_width)),
                (gap_c, gap_row),
                other,
            )?;
        }
        if style.justify_content == JustifyContent::Stretch {
            // `normal` content distribution stretches `auto` tracks.
            stretch_auto_tracks(&mut tracks.columns, inner_width, gap_c);
        }

        // Rows, at the column widths.
        reset_contributions(items);
        baseline_shims(
            tree,
            items,
            &tracks.columns,
            gap_c,
            style,
            pass.dir,
            inner_width,
        )?;
        if !perform && items.iter().any(|item| item.baseline_aligned) {
            // Those items were laid out for this measure only.
            tree.forget_layout(id)?;
        }
        let (height, gap_r) = size_rows(tree, pass, tracks, items, inner_width, (gap_c, gap_row))?;
        if rows_matter && known_rows.is_none() {
            known_rows = Some(tracks.rows.clone());
            continue;
        }
        return Ok(GridSize {
            width,
            inner_width,
            height,
            inner_height: (height - pass.pb.1).max(0.0),
            gap_col: gap_c,
            gap_row: gap_r,
        });
    }
}

/// Positions the items in their areas and lays out what is inside them.
#[inline(never)]
fn place_grid_items(
    tree: &mut LayoutTree,
    pass: &GridPass,
    tracks: &GridTracks,
    items: &[Item],
    size: &GridSize,
    offsets: (&[f32], &[f32]),
) -> Result<(), LayoutError> {
    let (style, dir, pb) = (pass.style, pass.dir, pass.bounds.pb);
    let (columns, rows) = (&tracks.columns, &tracks.rows);
    let (col_offsets, row_offsets) = offsets;
    let rtl = matches!(dir, Direction::Rtl);
    for item in items {
        let x0 = col_offsets.get(item.column.0).copied().unwrap_or(0.0);
        let x1 = area_end(col_offsets, columns, item.column);
        let y0 = row_offsets.get(item.row.0).copied().unwrap_or(0.0);
        let y1 = area_end(row_offsets, rows, item.row);
        let area = Size::new(
            area_size(columns, item.column, x1 - x0),
            area_size(rows, item.row, y1 - y0),
        );
        hand_down_subgrid(
            tree,
            item,
            Some(columns),
            size.gap_col,
            Some(rows),
            size.gap_row,
        )?;
        let (x, y, item_size) = place_in_area(tree, item, style, dir, area)?;
        let logical_x = x0 + x;
        let phys_x = if rtl {
            pb.left + size.inner_width - logical_x - item_size.width
        } else {
            pb.left + logical_x
        };
        let mut pos = Size::new(phys_x, pb.top + y0 + y);
        let st = tree.stored_style(item.id)?;
        if st.position_type == PositionType::Relative {
            let item_dir = resolve_direction(st.direction, dir);
            let (dx, dy) =
                relative_offset(st, item_dir, Size::new(Some(area.width), Some(area.height)));
            pos.width += dx;
            pos.height += dy;
        }
        tree.set_layout(
            item.id,
            Layout {
                x: pos.width,
                y: pos.height,
                width: item_size.width,
                height: item_size.height,
            },
        )?;
        // A plain leaf has nothing inside to lay out: its box is the
        // one just set.
        if !crate::flex::is_plain_leaf(tree, item.id, tree.stored_style(item.id)?)? {
            compute(
                tree,
                item.id,
                Size::new(Some(item_size.width), Some(item_size.height)),
                Size::new(Some(area.width), Some(area.height)),
                Size::new(
                    AvailableSpace::Definite(item_size.width),
                    AvailableSpace::Definite(item_size.height),
                ),
                true,
                dir,
            )?;
        }
    }
    Ok(())
}

/// Lays out the absolute children of a positioned grid, and the absolute
/// descendants reached through `static` children (§9).
fn grid_absolutes(
    tree: &mut LayoutTree,
    children: &[NodeId],
    pass: &GridPass,
    tracks: &GridTracks,
    size: &GridSize,
    offsets: (&[f32], &[f32]),
) -> Result<(), LayoutError> {
    let (style, dir) = (pass.style, pass.dir);
    let geometry = GridGeometry {
        col_offsets: offsets.0,
        row_offsets: offsets.1,
        columns: &tracks.columns,
        rows: &tracks.rows,
        before_c: tracks.before.0,
        before_r: tracks.before.1,
        names_c: &tracks.explicit_c.names,
        names_r: &tracks.explicit_r.names,
        pb: pass.bounds.pb,
        border: resolve_border(&style.rare.border, dir),
        size: Size::new(size.width, size.height),
        inner: Size::new(size.inner_width, size.inner_height),
        rtl: matches!(dir, Direction::Rtl),
    };
    for &child in children {
        let child_style = tree.shared_style(child)?;
        if child_style.display == Display::None {
            continue;
        }
        match child_style.position_type {
            // §9: the containing block is the grid area its lines
            // name; `auto` lines are the padding edges.
            PositionType::Absolute => {
                layout_grid_absolute(tree, child, &child_style, style, dir, &geometry)?;
            }
            PositionType::Static => {
                let layout = tree.unrounded(child)?;
                grid_absolute_descendants(
                    tree,
                    child,
                    (layout.x, layout.y),
                    style,
                    dir,
                    &geometry,
                )?;
            }
            PositionType::Relative => {}
        }
    }
    Ok(())
}

/// Lays out a grid container. Same contract as the flex container: returns
/// the border-box size and, with `perform`, positions the items.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(crate) fn grid_container(
    tree: &mut LayoutTree,
    id: NodeId,
    style: &NodeStyle,
    dir: Direction,
    bounds: &Bounds,
    children: &[NodeId],
    known: Size<Option<f32>>,
    gap_base: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    perform: bool,
) -> Result<Size<f32>, LayoutError> {
    let template = tree.grid_template(id)?.cloned().unwrap_or_default();
    // A subgrid axis takes the parent's spanned tracks and gap.
    let sub_c = if template.is_subgrid_columns() {
        tree.subgrid_tracks(id, false)?.cloned()
    } else {
        None
    };
    let sub_r = if template.is_subgrid_rows() {
        tree.subgrid_tracks(id, true)?.cloned()
    } else {
        None
    };
    let pb = (bounds.pb.horizontal(), bounds.pb.vertical());
    let pass = GridPass {
        style,
        dir,
        bounds,
        known,
        available,
        inner: Size::new(
            known.width.map(|w| (w - pb.0).max(0.0)),
            known.height.map(|h| (h - pb.1).max(0.0)),
        ),
        pb,
    };
    let gaps = grid_gaps(
        &pass,
        gap_base,
        (
            sub_c.as_ref().map(|(_, gap)| *gap),
            sub_r.as_ref().map(|(_, gap)| *gap),
        ),
    );
    let mut items = grid_items(tree, children, perform)?;
    let mut tracks = grid_tracks(
        &pass,
        &template,
        &mut items,
        (
            sub_c.as_ref().map(|(sizes, _)| sizes.as_slice()),
            sub_r.as_ref().map(|(sizes, _)| sizes.as_slice()),
        ),
        gaps,
    );
    let size = size_grid(tree, id, &pass, &mut tracks, &mut items, gaps, perform)?;
    if perform {
        let col_offsets = track_offsets(
            &tracks.columns,
            size.inner_width,
            size.gap_col,
            from_justify(style.justify_content),
            style.safe.justify_content,
        );
        let row_offsets = track_offsets(
            &tracks.rows,
            size.inner_height,
            size.gap_row,
            from_align(style.align_content),
            style.safe.align_content,
        );
        // The grid's own first baseline comes from its first row.
        let first_row = items.iter().filter(|it| it.row.0 == 0).count();
        tree.set_first_line(id, first_row)?;
        let offsets = (col_offsets.as_slice(), row_offsets.as_slice());
        place_grid_items(tree, &pass, &tracks, &items, &size, offsets)?;
        if style.position_type != PositionType::Static {
            grid_absolutes(tree, children, &pass, &tracks, &size, offsets)?;
        }
    }
    Ok(Size::new(size.width, size.height))
}

/// Absolute descendants reached through `static` children: the grid is
/// still their containing block, so their grid lines place them (§9).
/// `offset` is `node`'s border-box origin in the grid's.
fn grid_absolute_descendants(
    tree: &mut LayoutTree,
    node: NodeId,
    offset: (f32, f32),
    container: &NodeStyle,
    dir: Direction,
    g: &GridGeometry,
) -> Result<(), LayoutError> {
    let mut children = Vec::new();
    tree.flow_children(node, &mut children)?;
    for child in children {
        let child_style = tree.shared_style(child)?;
        if child_style.display == Display::None {
            continue;
        }
        match child_style.position_type {
            PositionType::Absolute => {
                layout_grid_absolute(tree, child, &child_style, container, dir, g)?;
                // Placed in the grid's coordinates; stored in the parent's.
                let mut layout = tree.unrounded(child)?;
                layout.x -= offset.0;
                layout.y -= offset.1;
                tree.set_layout(child, layout)?;
            }
            PositionType::Static => {
                let layout = tree.unrounded(child)?;
                grid_absolute_descendants(
                    tree,
                    child,
                    (offset.0 + layout.x, offset.1 + layout.y),
                    container,
                    dir,
                    g,
                )?;
            }
            PositionType::Relative => {}
        }
    }
    Ok(())
}

fn area_end(offsets: &[f32], tracks: &[Track], range: (usize, usize)) -> f32 {
    // The end of the last track of the range (gaps after it excluded).
    let last = range.1.saturating_sub(1);
    let start = offsets.get(last).copied().unwrap_or(0.0);
    start + tracks.get(last).map_or(0.0, |t| t.base)
}

/// The size of a grid area on one axis. An area of one track is that
/// track's size, exactly: `(offset + size) - offset` can lose the last bit,
/// and a text sized to its own max-content width would then wrap in the
/// column it defined. A span keeps the difference of its edges, which
/// includes the gaps and the space `justify-content` put between tracks.
fn area_size(tracks: &[Track], range: (usize, usize), between_edges: f32) -> f32 {
    let one = (range.1 == range.0 + 1)
        .then(|| tracks.get(range.0))
        .flatten();
    one.map_or(between_edges, |t| t.base).max(0.0)
}

/// Sizes an item in its grid area and aligns it (§10.3–10.4): stretched
/// when its size is `auto` and it aligns `stretch`, else its fit-content
/// size; auto margins absorb the free space.
fn place_in_area(
    tree: &mut LayoutTree,
    item: &Item,
    container: &NodeStyle,
    dir: Direction,
    area: Size<f32>,
) -> Result<(f32, f32, Size<f32>), LayoutError> {
    let st = tree.stored_style(item.id)?;
    let item_dir = resolve_direction(st.direction, dir);
    let parent = Size::new(Some(area.width), Some(area.height));
    let bounds = Bounds::of(st, item_dir, parent);
    let margins = resolve_margins(st, item_dir, Some(area.width));
    let m = margins.sides;
    let rtl = matches!(dir, Direction::Rtl);
    // Inline axis start/end margins in logical (direction) terms.
    let (m_start, m_end, auto_start, auto_end) = if rtl {
        (m.right, m.left, margins.auto_right, margins.auto_left)
    } else {
        (m.left, m.right, margins.auto_left, margins.auto_right)
    };
    let justify = justify_self(st, container.justify_items, item_dir == dir);
    let align = align_of(st, container.align_items);
    let safe_x = st.safe.justify_self || container.safe.justify_items;
    let safe_y = st.safe.align_self || container.safe.align_items;
    let has_ratio = st.aspect_ratio.is_some();
    let stretch_w = justify == AlignItems::Stretch
        && bounds.size.width.is_none()
        && !bounds.keyword.width
        && !auto_start
        && !auto_end
        && !(has_ratio && bounds.size.height.is_some());
    let stretch_h = align == AlignItems::Stretch
        && bounds.size.height.is_none()
        && !bounds.keyword.height
        && !margins.auto_top
        && !margins.auto_bottom
        && !has_ratio;
    let width_known = if stretch_w {
        Some(bounds.clamp_width((area.width - m_start - m_end).max(0.0)))
    } else {
        None
    };
    let height_known = if stretch_h {
        Some(bounds.clamp_height((area.height - m.top - m.bottom).max(0.0)))
    } else {
        None
    };
    let available = Size::new(
        AvailableSpace::Definite((area.width - m_start - m_end).max(0.0)),
        AvailableSpace::Definite((area.height - m.top - m.bottom).max(0.0)),
    );
    // A plain leaf stretched on both axes has the size of its area: there
    // is nothing to ask it.
    let stretched = match (width_known, height_known) {
        (Some(w), Some(h)) if crate::flex::is_plain_leaf(tree, item.id, st)? => {
            Some(Size::new(w, h))
        }
        _ => None,
    };
    let size = match stretched {
        Some(size) => size,
        None => compute(
            tree,
            item.id,
            Size::new(width_known, height_known),
            parent,
            available,
            false,
            item_dir,
        )?,
    };
    let free_w = area.width - size.width - m_start - m_end;
    // `safe` keeps an overflowing item at the start of its area.
    let justify = if safe_x && free_w < 0.0 {
        AlignItems::FlexStart
    } else {
        justify
    };
    let x = if auto_start || auto_end {
        let space = free_w.max(0.0);
        match (auto_start, auto_end) {
            (true, true) => m_start + space / 2.0,
            (true, false) => m_start + space,
            _ => m_start,
        }
    } else {
        m_start
            + match justify {
                AlignItems::Center => free_w / 2.0,
                AlignItems::FlexEnd => free_w,
                _ => 0.0,
            }
    };
    let free_h = area.height - size.height - m.top - m.bottom;
    let align = if safe_y && free_h < 0.0 {
        AlignItems::FlexStart
    } else {
        align
    };
    let y = if margins.auto_top || margins.auto_bottom {
        let space = free_h.max(0.0);
        match (margins.auto_top, margins.auto_bottom) {
            (true, true) => m.top + space / 2.0,
            (true, false) => m.top + space,
            _ => m.top,
        }
    } else {
        m.top
            + match align {
                AlignItems::Center => free_h / 2.0,
                AlignItems::FlexEnd => free_h,
                // Down to the row's shared baseline.
                AlignItems::Baseline => item.baseline_shim,
                _ => 0.0,
            }
    };
    let _ = (clamp, padding_border, Length::Auto);
    Ok((x, y, size))
}

/// Inline-axis alignment of an item in its area; `self-start`/`self-end`
/// follow the item's own direction.
fn justify_self(style: &NodeStyle, justify_items: AlignItems, same_direction: bool) -> AlignItems {
    align_in_direction(style.justify_self, justify_items, same_direction)
}

/// The laid-out grid, for absolutely positioned children.
struct GridGeometry<'a> {
    col_offsets: &'a [f32],
    row_offsets: &'a [f32],
    columns: &'a [Track],
    rows: &'a [Track],
    before_c: usize,
    before_r: usize,
    names_c: &'a [Vec<GridName>],
    names_r: &'a [Vec<GridName>],
    pb: crate::flex::Sides,
    border: crate::flex::Sides,
    size: Size<f32>,
    inner: Size<f32>,
    rtl: bool,
}

/// The containing block of an absolute grid child on one axis, as
/// (start, end) in the container's border-box coordinates, before RTL. A
/// start line is the start of the track after it, an end line the end of
/// the track before it: gaps stay outside the area.
#[allow(clippy::too_many_arguments)]
fn absolute_area(
    placement: GridPlacement,
    names: &[Vec<GridName>],
    before: usize,
    offsets: &[f32],
    tracks: &[Track],
    pb_start: f32,
    border_start: f32,
    padding_end: f32,
) -> (f32, f32) {
    let count = tracks.len();
    // Names, numbers and spans as for in-flow items; a line outside the
    // grid is `auto` (§9.1), the padding edge.
    let (start, end) = resolve_lines(placement, names.len() as i32, names);
    let to_track = |line: Option<i32>| {
        line.and_then(|l| usize::try_from(l + before as i32).ok())
            .filter(|&i| i <= count)
    };
    let (start, end) = (to_track(start), to_track(end));
    // Lines of collapsed tracks fold onto the nearest real track's edge.
    let first_offset = offsets.first().copied().unwrap_or(0.0);
    let end_at = |i: usize| {
        (0..i.min(count))
            .rev()
            .find(|&j| tracks.get(j).is_some_and(|t| !t.collapsed))
            .map_or(first_offset, |j| {
                offsets.get(j).copied().unwrap_or(0.0) + tracks.get(j).map_or(0.0, |t| t.base)
            })
    };
    let start_at = |i: usize| {
        (i..count)
            .find(|&j| tracks.get(j).is_some_and(|t| !t.collapsed))
            .map_or_else(|| end_at(count), |j| offsets.get(j).copied().unwrap_or(0.0))
    };
    (
        start.map_or(border_start, |i| pb_start + start_at(i)),
        end.map_or(padding_end, |i| pb_start + end_at(i)),
    )
}

fn layout_grid_absolute(
    tree: &mut LayoutTree,
    child: NodeId,
    style: &NodeStyle,
    container: &NodeStyle,
    dir: Direction,
    g: &GridGeometry,
) -> Result<(), LayoutError> {
    // Containing block edges in border-box coordinates (logical inline axis).
    let (x0, x1) = absolute_area(
        style.rare.grid_column,
        g.names_c,
        g.before_c,
        g.col_offsets,
        g.columns,
        if g.rtl { g.pb.right } else { g.pb.left },
        if g.rtl { g.border.right } else { g.border.left },
        g.size.width - if g.rtl { g.border.left } else { g.border.right },
    );
    let (y0, y1) = absolute_area(
        style.rare.grid_row,
        g.names_r,
        g.before_r,
        g.row_offsets,
        g.rows,
        g.pb.top,
        g.border.top,
        g.size.height - g.border.bottom,
    );
    let _ = g.inner;
    // Physical x of the area.
    let (left, right) = if g.rtl {
        (g.size.width - x1, g.size.width - x0)
    } else {
        (x0, x1)
    };
    let area = Size::new((right - left).max(0.0), (y1 - y0).max(0.0));
    let item_dir = resolve_direction(style.direction, dir);
    let base = Size::new(Some(area.width), Some(area.height));
    let bounds = Bounds::of(style, item_dir, base);
    let inset = |side, b: f32| style.rare.inset.resolve(side, item_dir).resolve(b);
    let il = inset(PhysicalEdge::Left, area.width);
    let ir = inset(PhysicalEdge::Right, area.width);
    let it = inset(PhysicalEdge::Top, area.height);
    let ib = inset(PhysicalEdge::Bottom, area.height);
    let margins = resolve_margins(style, item_dir, Some(area.width));
    let m = margins.sides;
    let mut width = bounds.size.width;
    if width.is_none() && !bounds.keyword.width {
        if let (Some(l), Some(r)) = (il, ir) {
            width = Some(area.width - l - r - m.horizontal());
        }
    }
    let mut height = bounds.size.height;
    // With a width and an aspect ratio, the ratio gives the height, not the
    // insets (CSS Sizing 4 §5.1).
    if height.is_none()
        && !bounds.keyword.height
        && !(style.aspect_ratio.is_some() && width.is_some())
    {
        if let (Some(t), Some(b)) = (it, ib) {
            height = Some(area.height - t - b - m.vertical());
        }
    }
    // With no insets on an axis, `stretch` fills the area.
    let justify = justify_self(style, container.justify_items, item_dir == dir);
    let align = align_of(style, container.align_items);
    // Absolute boxes do not stretch by `normal`; only an explicit stretch.
    if width.is_none()
        && !bounds.keyword.width
        && il.is_none()
        && ir.is_none()
        && justify == AlignItems::Stretch
        && style.justify_self == crate::style::AlignSelf::Stretch
    {
        width = Some(area.width - m.horizontal());
    }
    if height.is_none()
        && !bounds.keyword.height
        && it.is_none()
        && ib.is_none()
        && align == AlignItems::Stretch
        && style.align_self == crate::style::AlignSelf::Stretch
    {
        height = Some(area.height - m.vertical());
    }
    let width = width.map(|w| bounds.clamp_width(w.max(0.0)));
    let height = height.map(|h| bounds.clamp_height(h.max(0.0)));
    let available = Size::new(
        AvailableSpace::Definite(
            (area.width - il.unwrap_or(0.0) - ir.unwrap_or(0.0) - m.horizontal()).max(0.0),
        ),
        AvailableSpace::Definite(
            (area.height - it.unwrap_or(0.0) - ib.unwrap_or(0.0) - m.vertical()).max(0.0),
        ),
    );
    let size = compute(
        tree,
        child,
        Size::new(width, height),
        base,
        available,
        false,
        item_dir,
    )?;
    compute(
        tree,
        child,
        Size::new(Some(size.width), Some(size.height)),
        base,
        Size::new(
            AvailableSpace::Definite(size.width),
            AvailableSpace::Definite(size.height),
        ),
        true,
        item_dir,
    )?;
    let rtl_item = matches!(item_dir, Direction::Rtl);
    let x = match (il, ir) {
        (Some(_), Some(r)) if rtl_item => right - r - m.right - size.width,
        (Some(l), _) => left + l + m.left,
        (None, Some(r)) => right - r - m.right - size.width,
        (None, None) => {
            let free = area.width - size.width - m.horizontal();
            let offset = match justify {
                AlignItems::Center => free / 2.0,
                AlignItems::FlexEnd => free,
                _ => 0.0,
            };
            if g.rtl {
                right - m.right - offset - size.width
            } else {
                left + m.left + offset
            }
        }
    };
    let y = match (it, ib) {
        (Some(t), _) => y0 + t + m.top,
        (None, Some(b)) => y1 - b - m.bottom - size.height,
        (None, None) => {
            let free = area.height - size.height - m.vertical();
            y0 + m.top
                + match align {
                    AlignItems::Center => free / 2.0,
                    AlignItems::FlexEnd => free,
                    _ => 0.0,
                }
        }
    };
    tree.set_layout(
        child,
        Layout {
            x,
            y,
            width: size.width,
            height: size.height,
        },
    )
}
