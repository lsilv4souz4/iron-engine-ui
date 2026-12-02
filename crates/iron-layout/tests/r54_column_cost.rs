//! Cost of laying out a column of N chips again after one
//! chip widens (its icon slot goes from 0 to 18 points and back), the case
//! that a skipped measure made about 43% cheaper. Percentiles of 2,000
//! layouts. Run it in release:
//! `cargo test --release -p iron-layout --test r54_column_cost -- --nocapture`;
//! with `IRON_TIME_BUDGETS` set the median is held to a budget.
#![cfg(not(target_arch = "wasm32"))]

use iron_layout::{
    AlignItems, AvailableSpace, Edge, Edges, FlexDirection, LayoutError, LayoutTree, Length,
    NodeId, Size, Style,
};
use std::time::Instant;

/// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
/// battery sets it, alone and in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

/// The column of `n` chips (the shape of `r54_fewer_passes.rs`) in a
/// window of a known size; returns the tree, the root and the icon slots.
fn page(n: usize) -> Result<(LayoutTree, NodeId, Vec<NodeId>), LayoutError> {
    let mut tree = LayoutTree::new();
    let (mut rows, mut icons) = (Vec::new(), Vec::new());
    for _ in 0..n {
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

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn one_widening_chip_in_a_long_column() -> Result<(), LayoutError> {
    let room = Size::new(
        AvailableSpace::Definite(1280.0),
        AvailableSpace::Definite(800.0),
    );
    println!(
        "{:<8} {:>8} {:>8} {:>8}",
        "chips", "p50 us", "p95 us", "p99 us"
    );
    for n in [50usize, 200, 800] {
        let (mut tree, root, icons) = page(n)?;
        tree.compute_layout(root, room)?;
        let icon = *icons.get(7).ok_or(LayoutError::InvalidNode)?;
        let mut times = Vec::with_capacity(2000);
        for k in 0..2000 {
            let mut style = tree.style(icon)?;
            style.size.width = Length::Points(if k % 2 == 0 { 18.0 } else { 0.0 });
            tree.set_style(icon, style)?;
            let started = Instant::now();
            tree.compute_layout(root, room)?;
            times.push(started.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(f64::total_cmp);
        let at = |q: f64| {
            times
                .get(((times.len() - 1) as f64 * q) as usize)
                .copied()
                .unwrap_or_default()
        };
        println!(
            "{n:<8} {:>8.1} {:>8.1} {:>8.1}",
            at(0.50),
            at(0.95),
            at(0.99)
        );
        if time_budgets() {
            // About 6.8 us (50 chips), 23.3 us (200) and 93.3 us (800) at the
            // median in release; the limit leaves room for a slower run.
            let limit = match n {
                50 => 18.0,
                200 => 60.0,
                _ => 240.0,
            };
            assert!(at(0.50) < limit, "{n} chips: p50 {:.1} us", at(0.50));
        }
    }
    Ok(())
}
