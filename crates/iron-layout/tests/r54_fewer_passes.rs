//! One item that changes in a long column does not make the column go
//! over all its items four times. Two of those passes asked again what was
//! already known:
//!
//! - "how big without your own height?" of a column whose height is `auto`
//!   is "how big?": the answer is the same, so the cache key is too;
//! - the width of a column that its parent stretches across a known width
//!   was measured and then thrown away for the stretched one.
//!
//! The limits are the counts measured when the test was written. A change
//! that lowers a count is an improvement: lower the limit with it.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AlignContent, AlignItems, AvailableSpace, Edge, Edges, FlexDirection, FlexWrap, Gap,
    JustifyContent, LayoutError, LayoutTree, Length, NodeId, Size, Style,
};

const N: usize = 200;

/// A chip: a row with a fixed height and side padding, an icon slot and a
/// measured label.
fn chip(tree: &mut LayoutTree) -> Result<(NodeId, NodeId), LayoutError> {
    let icon = tree.new_node(Style {
        size: Size::new(Length::Points(0.0), Length::Points(18.0)),
        ..Style::default()
    });
    let label = tree.new_node(Style::default());
    tree.set_measure(
        label,
        Some(Box::new(|known, _| {
            Size::new(known.width.unwrap_or(48.0), known.height.unwrap_or(20.0))
        })),
    )?;
    tree.set_measure_ignores_height(label, true)?;
    let row = tree.new_node(Style {
        size: Size::new(Length::Auto, Length::Points(32.0)),
        padding: Edges::all(Length::Points(0.0))
            .with(Edge::Left, Length::Points(16.0))
            .with(Edge::Right, Length::Points(16.0)),
        align_items: AlignItems::Center,
        ..Style::default()
    });
    tree.set_children(row, &[icon, label])?;
    Ok((row, icon))
}

/// A window (a column of a known size) holding a column of `N` chips whose
/// height is its content's, as a scrolling page is laid out.
fn page() -> Result<(LayoutTree, NodeId, Vec<NodeId>), LayoutError> {
    let mut tree = LayoutTree::new();
    let (mut rows, mut icons) = (Vec::new(), Vec::new());
    for _ in 0..N {
        let (row, icon) = chip(&mut tree)?;
        rows.push(row);
        icons.push(icon);
    }
    let column = tree.new_node(Style {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        ..Style::default()
    });
    tree.set_children(column, &rows)?;
    let root = tree.new_node(Style {
        flex_direction: FlexDirection::Column,
        size: Size::new(Length::Points(1280.0), Length::Points(800.0)),
        ..Style::default()
    });
    tree.set_children(root, &[column])?;
    Ok((tree, root, icons))
}

fn room() -> Size<AvailableSpace> {
    Size::new(
        AvailableSpace::Definite(1280.0),
        AvailableSpace::Definite(800.0),
    )
}

#[test]
fn one_chip_that_widens_goes_over_the_column_twice() -> Result<(), LayoutError> {
    let (mut tree, root, icons) = page()?;
    tree.compute_layout(root, room())?;
    let icon = *icons.get(7).ok_or(LayoutError::InvalidNode)?;
    let mut style = tree.style(icon)?;
    style.size.width = Length::Points(18.0);
    tree.set_style(icon, style)?;
    tree.reset_stats();
    tree.compute_layout(root, room())?;
    let stats = tree.stats();
    assert!(
        stats.nodes_computed <= COMPUTED,
        "{stats:?} (limit {COMPUTED} nodes computed)"
    );
    // Each pass over the column asks every chip once or twice.
    assert!(
        stats.cache_hits <= HITS,
        "{stats:?} (limit {HITS} cache hits for {N} chips)"
    );
    Ok(())
}

const COMPUTED: u64 = 5;
const HITS: u64 = 3 * N as u64 + 3;

/// The boxes of every node, in creation order.
fn all_boxes(tree: &LayoutTree, nodes: &[NodeId]) -> Result<Vec<[f32; 4]>, LayoutError> {
    nodes
        .iter()
        .map(|&id| {
            let l = tree.layout(id)?;
            Ok([l.x, l.y, l.width, l.height])
        })
        .collect()
}

/// One shape of the column for [`the_skipped_passes_change_no_box`].
#[derive(Debug, Clone, Copy)]
struct Case {
    align: AlignItems,
    min: Option<f32>,
    max: Option<f32>,
    margin: f32,
    /// `flex-wrap: wrap` (lines packed at the start): no stretch across a
    /// known line, so nothing may be skipped.
    wrap: bool,
    grow: f32,
    shrink: f32,
    justify: JustifyContent,
    gap: f32,
    /// A row width in percent of the column.
    percent: Option<f32>,
}

const fn case(align: AlignItems) -> Case {
    Case {
        align,
        min: None,
        max: None,
        margin: 0.0,
        wrap: false,
        grow: 0.0,
        shrink: 1.0,
        justify: JustifyContent::FlexStart,
        gap: 0.0,
        percent: None,
    }
}

fn cases() -> Vec<Case> {
    let stretch = case(AlignItems::Stretch);
    vec![
        stretch,
        Case {
            min: Some(300.0),
            margin: 8.0,
            ..stretch
        },
        Case {
            max: Some(200.0),
            margin: 4.0,
            ..stretch
        },
        case(AlignItems::FlexStart),
        Case {
            min: Some(100.0),
            max: Some(400.0),
            margin: 2.0,
            ..case(AlignItems::Center)
        },
        Case {
            grow: 1.0,
            gap: 6.0,
            ..stretch
        },
        Case {
            shrink: 0.0,
            justify: JustifyContent::SpaceBetween,
            ..stretch
        },
        Case {
            justify: JustifyContent::Center,
            gap: 3.0,
            ..case(AlignItems::FlexEnd)
        },
        // In a column, baseline alignment is start alignment.
        case(AlignItems::Baseline),
        Case {
            wrap: true,
            ..stretch
        },
        Case {
            wrap: true,
            margin: 5.0,
            ..case(AlignItems::FlexStart)
        },
        Case {
            percent: Some(50.0),
            ..stretch
        },
        Case {
            percent: Some(25.0),
            min: Some(200.0),
            ..case(AlignItems::Center)
        },
    ]
}

/// What a row of the case is wide, worked out by hand: a stretched row spans
/// the line less its margins (the column's width on one line; the widest row
/// when the lines wrap and are packed); any other row is as wide as its
/// content (padding, icon, label); a percent width is of the column; the
/// limits clamp each.
fn expected_width(c: &Case, icon: f32) -> f32 {
    let limit = |w: f32| {
        let w = c.max.map_or(w, |m| w.min(m));
        c.min.map_or(w, |m| w.max(m))
    };
    let content = |icon: f32| 16.0 + icon + 48.0 + 16.0;
    if let Some(p) = c.percent {
        return limit(640.0 * p / 100.0);
    }
    match (c.align, c.wrap) {
        (AlignItems::Stretch, false) => limit(640.0 - 2.0 * c.margin),
        // The one line is as wide as the widest row (the one with the icon).
        (AlignItems::Stretch, true) => limit(content(18.0)),
        _ => limit(content(icon)),
    }
}

/// The column of chips in every shape of [`cases`], with one icon
/// that widens: the layout kept along is the one a fresh tree gives, and
/// every row is as wide as worked out by hand. The layout skips the measure of
/// a row stretched across a known line and merges "without your own height"
/// into the plain question for an auto height; checked by mutation: skipping
/// the measure for every row fails here.
#[test]
fn the_skipped_passes_change_no_box() -> Result<(), LayoutError> {
    for c in cases() {
        let build = |width: f32| -> Result<(LayoutTree, NodeId, Vec<NodeId>, NodeId), LayoutError> {
            let mut tree = LayoutTree::new();
            let mut nodes = Vec::new();
            let mut rows = Vec::new();
            let mut changed = None;
            for i in 0..12 {
                let (row, icon) = chip(&mut tree)?;
                let mut style = tree.style(row)?;
                style.min_size.width = c.min.map_or(Length::Auto, Length::Points);
                style.max_size.width = c.max.map_or(Length::Auto, Length::Points);
                style.margin = Edges::all(Length::Points(0.0))
                    .with(Edge::Left, Length::Points(c.margin))
                    .with(Edge::Right, Length::Points(c.margin));
                style.flex_grow = c.grow;
                style.flex_shrink = c.shrink;
                if let Some(p) = c.percent {
                    style.size.width = Length::Percent(p);
                }
                tree.set_style(row, style)?;
                if i == 5 {
                    let mut s = tree.style(icon)?;
                    s.size.width = Length::Points(width);
                    tree.set_style(icon, s)?;
                    changed = Some(icon);
                }
                nodes.push(row);
                nodes.push(icon);
                rows.push(row);
            }
            let column = tree.new_node(Style {
                flex_direction: FlexDirection::Column,
                flex_wrap: if c.wrap {
                    FlexWrap::Wrap
                } else {
                    FlexWrap::NoWrap
                },
                align_content: AlignContent::FlexStart,
                align_items: c.align,
                justify_content: c.justify,
                gap: Gap {
                    row: Length::Points(c.gap),
                    column: Length::Points(c.gap),
                },
                ..Style::default()
            });
            tree.set_children(column, &rows)?;
            let root = tree.new_node(Style {
                flex_direction: FlexDirection::Column,
                size: Size::new(Length::Points(640.0), Length::Points(480.0)),
                ..Style::default()
            });
            tree.set_children(root, &[column])?;
            nodes.push(column);
            Ok((tree, root, nodes, changed.ok_or(LayoutError::InvalidNode)?))
        };
        let (mut kept, root, nodes, icon) = build(0.0)?;
        kept.compute_layout(root, room())?;
        let mut style = kept.style(icon)?;
        style.size.width = Length::Points(18.0);
        kept.set_style(icon, style)?;
        kept.compute_layout(root, room())?;
        let (mut fresh, fresh_root, fresh_nodes, _) = build(18.0)?;
        fresh.compute_layout(fresh_root, room())?;
        assert_eq!(
            all_boxes(&kept, &nodes)?,
            all_boxes(&fresh, &fresh_nodes)?,
            "{c:?}"
        );
        for (index, &row) in nodes.iter().step_by(2).take(12).enumerate() {
            let icon = if index == 5 { 18.0 } else { 0.0 };
            assert_eq!(
                kept.layout(row)?.width,
                expected_width(&c, icon),
                "row {index}, {c:?}"
            );
        }
    }
    Ok(())
}
