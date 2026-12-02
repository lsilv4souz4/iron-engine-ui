//! Cost of long lists, select-all, the tree
//! at rest, the paginator and the tree queries.
//!
//! Operation counts are asserted; times are only printed. Medians of five
//! runs after one warm-up, in release:
//! `cargo test --release -p iron-engine-ui --test grid r62_x25 -- --nocapture`.
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::tree_view::{Md3TreeView, TreeNode, TreeSelection, VecTreeProvider};
use iron_engine_ui::widgets::{
    ListSelection, Md3Paginator, Md3VirtualGrid, Md3VirtualList, Pagination,
};

const W: f32 = 800.0;
const H: f32 = 400.0;

fn key_ctrl_a() -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: KeyCode::A.vk(),
        shift: false,
        ctrl: true,
        alt: false,
    })
}

/// Median of five timed runs after one warm-up run; `run` returns microseconds.
fn median_us(mut run: impl FnMut() -> Result<f64, String>) -> Result<f64, String> {
    run()?;
    let mut samples = Vec::with_capacity(5);
    for _ in 0..5 {
        samples.push(run()?);
    }
    samples.sort_by(f64::total_cmp);
    Ok(samples[2])
}

/// Roots `0..roots`, each with 99 children: 100 000 nodes at 1 000 roots.
fn tree_provider(roots: usize) -> VecTreeProvider {
    VecTreeProvider::new(
        (0..roots)
            .map(|r| {
                TreeNode::new(format!("Pasta {r}")).with_children(
                    (0..99)
                        .map(|c| TreeNode::new(format!("Arquivo {r}-{c}")))
                        .collect(),
                )
            })
            .collect(),
    )
}

#[test]
fn r62_x25_grid_publishes_ids_only_for_mounted_items() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3VirtualGrid::from_labels(100_000, 120.0, 160.0, |i| {
            format!("Produto {i}")
        }));
    Frame::draw(&mut root, W, H);
    // Scrolls through the first 10 000 items, ten rows of five at a time.
    for item in (0..10_000).step_by(50) {
        root.downcast_mut::<Md3VirtualGrid>()
            .ok_or("root is not Md3VirtualGrid")?
            .focus_item(item);
        Frame::draw(&mut root, W, H);
    }
    let grid = root
        .downcast_ref::<Md3VirtualGrid>()
        .ok_or("root is not Md3VirtualGrid")?;
    let mounted = grid.mounted_items().len();
    let ids = grid.published_id_count();
    eprintln!("10 000 items scrolled: {ids} ids published, {mounted} mounted");
    if ids > mounted + 1 {
        return Err(format!(
            "{ids} ids published with {mounted} items mounted (expected: only the mounted ones and the focus)"
        ));
    }
    Ok(())
}

#[test]
fn r62_x25_cost_table() -> Result<(), String> {
    // A6: Ctrl+A over 10 million items with a change callback.
    let mut select_all_len = 0;
    let select_all_us = median_us(|| {
        let seen = Rc::new(Cell::new(0usize));
        let sink = seen.clone();
        let mut root: Box<dyn Widget> = Box::new(
            Md3VirtualList::from_labels(10_000_000, |i| format!("Item {i}"))
                .with_selection(ListSelection::Multi)
                .with_on_change(move |s| sink.set(s.len())),
        );
        let frame = Frame::draw(&mut root, W, H);
        let target = root
            .downcast_ref::<Md3VirtualList>()
            .ok_or("root is not Md3VirtualList")?
            .list_id();
        let rect = *frame.boxes.get(&target).ok_or("list box")?;
        let started = Instant::now();
        root.dispatch_event_to_target(target, &key_ctrl_a(), rect);
        let us = started.elapsed().as_secs_f64() * 1e6;
        select_all_len = seen.get();
        Ok(us)
    })?;
    eprintln!(
        "Ctrl+A over 10 million with on_change: median {select_all_us:.0} us, on_change received {select_all_len} selected items"
    );

    // Virtual list of 100 000 items at rest: frames with no change.
    let mut list_root: Box<dyn Widget> =
        Box::new(Md3VirtualList::from_labels(100_000, |i| format!("Fruta {i}")).with_height(40.0));
    Frame::draw(&mut list_root, W, H);
    let scroll_us = median_us(|| {
        let started = Instant::now();
        for _ in 0..1_000 {
            Frame::draw(&mut list_root, W, H);
        }
        Ok(started.elapsed().as_secs_f64() * 1e6 / 1_000.0)
    })?;
    eprintln!("list: frame with an idle list of 100 thousand items: median {scroll_us:.1} us");

    // A13: a tree of 100 000 nodes at rest (200 roots expanded).
    let mut tree: Box<dyn Widget> =
        Box::new(Md3TreeView::new(tree_provider(1_000)).with_selection(TreeSelection::Multi));
    let expand_us = {
        let started = Instant::now();
        for root_index in (0..200).rev() {
            tree.downcast_mut::<Md3TreeView>()
                .ok_or("root is not Md3TreeView")?
                .expand(root_index, true);
        }
        started.elapsed().as_secs_f64() * 1e6 / 200.0
    };
    Frame::draw(&mut tree, W, H);
    let rest_us = median_us(|| {
        let started = Instant::now();
        Frame::draw(&mut tree, W, H);
        Ok(started.elapsed().as_secs_f64() * 1e6)
    })?;
    eprintln!(
        "tree of 100 thousand nodes, idle frame: median {rest_us:.1} us; expand one node (mean of 200): {expand_us:.1} us"
    );

    // A17: queries of the tree (expanded set of 200 nodes).
    let tree_ref = tree
        .downcast_ref::<Md3TreeView>()
        .ok_or("root is not Md3TreeView")?;
    let expanded_len = tree_ref.expanded().len();
    let query_us = median_us(|| {
        let started = Instant::now();
        let n = tree_ref.expanded().len();
        let us = started.elapsed().as_secs_f64() * 1e6;
        if n != expanded_len {
            return Err("expanded() mudou de tamanho".to_string());
        }
        Ok(us)
    })?;
    eprintln!("expanded() with {expanded_len} expanded nodes: median {query_us:.2} us");

    // A16: paginator at rest.
    let mut pager: Box<dyn Widget> = Box::new(Md3Paginator::new(Pagination::new(10, 0)));
    Frame::draw(&mut pager, W, H);
    let pager_us = median_us(|| {
        let started = Instant::now();
        Frame::draw(&mut pager, W, H);
        Ok(started.elapsed().as_secs_f64() * 1e6)
    })?;
    eprintln!("idle paginator: median {pager_us:.1} us per frame");
    Ok(())
}

#[test]
fn r62_x25_select_all_hands_the_change_without_the_whole_index_list() -> Result<(), String> {
    let seen = Rc::new(Cell::new(0usize));
    let all_flag = Rc::new(Cell::new(false));
    let (sink, flag) = (seen.clone(), all_flag.clone());
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualList::from_labels(10_000_000, |i| format!("Item {i}"))
            .with_selection(ListSelection::Multi)
            .with_on_change(move |s| {
                sink.set(s.len());
                flag.set(s.is_all());
            }),
    );
    let frame = Frame::draw(&mut root, W, H);
    let target = root
        .downcast_ref::<Md3VirtualList>()
        .ok_or("root is not Md3VirtualList")?
        .list_id();
    let rect = *frame.boxes.get(&target).ok_or("list box")?;
    root.dispatch_event_to_target(target, &key_ctrl_a(), rect);
    let (delivered, all) = (seen.get(), all_flag.get());
    if delivered != 10_000_000 || !all {
        return Err(format!(
            "Ctrl+A over 10 million: on_change received {delivered} items (all selected: {all})"
        ));
    }
    Ok(())
}
