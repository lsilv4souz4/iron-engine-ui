//! The treegrid closes the gaps it had against the data grid:
//! pagination (`with_pagination`, a paginator under the body), range
//! selection (Shift+click from an anchor, Ctrl+A, `select_range`), a
//! horizontal scrollbar thumb that can be dragged, and `Column::with_cell`
//! building a widget per cell (the argument is the node id).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use crate::support;
use support::*;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::{Column, ColumnWidth};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{TreeNode, TreeSelection, VecTreeProvider};
use std::cell::Cell;
use std::rc::Rc;

const W: f32 = 720.0;
const H: f32 = 480.0;

fn flat(n: usize) -> VecTreeProvider {
    VecTreeProvider::new(
        (0..n)
            .map(|i| TreeNode::new(format!("Item {i:02}")).with_cell("v", i as i64))
            .collect(),
    )
}

fn columns() -> Vec<Column> {
    vec![Column::new("nome", "Item"), Column::new("v", "Valor")]
}

fn grid_of(root: &dyn Widget) -> &Md3TreeGrid {
    root.as_any()
        .downcast_ref::<Md3TreeGrid>()
        .expect("root is the treegrid")
}

fn grid_mut(root: &mut Box<dyn Widget>) -> &mut Md3TreeGrid {
    root.downcast_mut::<Md3TreeGrid>()
        .expect("root is the treegrid")
}

fn click_at(x: f32, y: f32, shift: bool, ctrl: bool) -> DomEvent {
    let mut e = DomEvent::new(DomEventKind::Click).with_modifiers(ctrl, shift, false);
    e.client_x = x;
    e.client_y = y;
    e
}

/// Center of visible row `row`'s first cell, after `frame`.
fn row_center(g: &Md3TreeGrid, row: usize) -> (f32, f32) {
    let r = g.row_rect(row).expect("row on screen");
    (r.x + 40.0, r.y + r.height * 0.5)
}

#[test]
fn pagination_shows_one_page_and_the_paginator_turns_it() {
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", flat(45)).with_pagination(10, [10, 25]));
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let g = grid_of(root.as_ref());
    assert_eq!(g.visible_len(), 45, "every row stays in the flattened list");
    assert_eq!(g.page_range(), 0..10);
    assert!(g.mounted_count() <= 10, "only the page is mounted");
    let p = g.paginator().expect("a paginator under the body");
    assert_eq!(p.range_text(), "1–10 of 45 rows");
    assert!(
        frame.text.iter().any(|t| t.text == "1–10 of 45 rows"),
        "the paginator is painted"
    );
    assert!(frame.text.iter().any(|t| t.text == "Item 00"));
    assert!(!frame.text.iter().any(|t| t.text == "Item 10"));

    // Focus the paginator (its default part is "next") and press Enter.
    let pid = p.id();
    root.dispatch_event_to_target(pid, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(pid, &key(KeyCode::Enter.vk()), rect);
    let frame = Frame::draw(&mut root, W, H);
    let g = grid_of(root.as_ref());
    assert_eq!(g.page_range(), 10..20);
    assert!(frame.text.iter().any(|t| t.text == "Item 10"));
    assert!(!frame.text.iter().any(|t| t.text == "Item 00"));
    // The focused row follows onto the page.
    assert_eq!(g.focus_cell().0, 11, "row 10 (aria row 11) has the focus");

    // Programmatic: last page is short.
    let g = grid_mut(&mut root);
    g.set_page(4);
    assert_eq!(g.page_range(), 40..45);
    let frame = Frame::draw(&mut root, W, H);
    assert!(frame.text.iter().any(|t| t.text == "Item 44"));
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()
        .expect("valid tree with a paginator");
    assert!(
        a11y.by_label("Next page").is_some(),
        "the paginator is a real child"
    );
    assert_idle(root.as_mut(), rect).expect("rests after paging");
}

#[test]
fn expanding_a_row_updates_the_total_and_keeps_the_page() {
    let provider = VecTreeProvider::new(vec![
        TreeNode::new("Pai").with_children(
            (0..12)
                .map(|i| TreeNode::new(format!("Filho {i}")))
                .collect(),
        ),
        TreeNode::new("Tio"),
    ]);
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", provider).with_pagination(5, [5]));
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root);
    assert_eq!(g.page_range(), 0..2);
    assert!(g.expand(0, true));
    assert_eq!(g.visible_len(), 14);
    assert_eq!(g.page_range(), 0..5);
    assert_eq!(g.paginator().unwrap().pagination().total_items(), 14);
}

#[test]
fn shift_click_selects_a_range_and_ctrl_a_selects_everything() {
    let selected = Rc::new(Cell::new(0usize));
    let seen = selected.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", flat(20))
            .with_selection(TreeSelection::Multi)
            .with_on_select(move |_, on| {
                seen.set(if on {
                    seen.get() + 1
                } else {
                    seen.get().saturating_sub(1)
                })
            }),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let g = grid_of(root.as_ref());
    let (x1, y1) = row_center(g, 1);
    let (x4, y4) = row_center(g, 4);
    root.handle_event(&click_at(x1, y1, false, false), rect);
    assert_eq!(grid_of(root.as_ref()).selected().len(), 1);
    root.handle_event(&click_at(x4, y4, true, false), rect);
    let g = grid_of(root.as_ref());
    assert_eq!(g.selected().len(), 4, "rows 1..=4 from the anchor");
    assert_eq!(selected.get(), 4, "one callback per newly selected node");
    // Shift+click above the anchor re-bases the range on the anchor.
    let (x0, y0) = row_center(g, 0);
    root.handle_event(&click_at(x0, y0, true, false), rect);
    let g = grid_of(root.as_ref());
    assert_eq!(g.selected().len(), 2, "rows 0..=1");
    // Ctrl+click toggles one without touching the rest.
    let (x5, y5) = row_center(g, 5);
    root.handle_event(&click_at(x5, y5, false, true), rect);
    assert_eq!(grid_of(root.as_ref()).selected().len(), 3);
    // Ctrl+A.
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let mut a = key(KeyCode::A.vk());
    if let DomEventKind::KeyDown { ctrl, .. } = &mut a.kind {
        *ctrl = true;
    }
    assert_eq!(root.handle_event(&a, rect), EventResponse::Consumed);
    assert_eq!(grid_of(root.as_ref()).selected().len(), 20);
    // Programmatic range and clearing.
    let g = grid_mut(&mut root);
    g.clear_selection();
    assert!(g.selected().is_empty());
    g.select_range(5, 2);
    assert_eq!(g.selected().len(), 4, "either order");
    // Shift+ArrowDown extends from the anchor set by a plain click (which,
    // in multi selection, toggles: start from nothing).
    grid_mut(&mut root).clear_selection();
    let g = grid_of(root.as_ref());
    let (x2, y2) = row_center(g, 2);
    root.handle_event(&click_at(x2, y2, false, false), rect);
    assert_eq!(grid_of(root.as_ref()).selected().len(), 1);
    for _ in 0..2 {
        let mut down = key(KeyCode::ArrowDown.vk());
        if let DomEventKind::KeyDown { shift, .. } = &mut down.kind {
            *shift = true;
        }
        root.handle_event(&down, rect);
    }
    let g = grid_of(root.as_ref());
    assert_eq!(g.selected().len(), 3, "rows 2..=4");
    assert_eq!(g.focus_cell().0, 5, "focus moved to row 4 (aria row 5)");
    assert_idle(root.as_mut(), rect).expect("rests after selecting");
}

#[test]
fn single_selection_ignores_the_range_keys() {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", flat(6)).with_selection(TreeSelection::Single),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let g = grid_of(root.as_ref());
    let (x1, y1) = row_center(g, 1);
    let (x3, y3) = row_center(g, 3);
    root.handle_event(&click_at(x1, y1, false, false), rect);
    root.handle_event(&click_at(x3, y3, true, false), rect);
    assert_eq!(grid_of(root.as_ref()).selected().len(), 1);
    let mut a = key(KeyCode::A.vk());
    if let DomEventKind::KeyDown { ctrl, .. } = &mut a.kind {
        *ctrl = true;
    }
    assert_eq!(root.handle_event(&a, rect), EventResponse::Ignored);
    assert_eq!(grid_of(root.as_ref()).selected().len(), 1);
}

#[test]
fn the_horizontal_thumb_follows_the_scroll_and_drags() {
    let cols: Vec<Column> = (0..12)
        .map(|i| {
            Column::new(format!("c{i}"), format!("Coluna {i}"))
                .with_width(ColumnWidth::Fixed(160.0))
        })
        .collect();
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(cols, "c0", flat(5)).with_horizontal_scroll(true));
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let g = grid_of(root.as_ref());
    assert!(g.max_scroll_x() > 0.0);
    let thumb = g
        .horizontal_thumb()
        .expect("a thumb while the columns overflow");
    assert!(thumb.width < W * 0.5 && thumb.width >= 24.0, "{thumb:?}");
    assert!((thumb.x - rect.x).abs() <= 2.5, "at the start: {thumb:?}");
    assert!(
        frame
            .instances
            .iter()
            .any(|i| (i.bounds[0] - thumb.x).abs() < 0.5 && (i.bounds[2] - thumb.width).abs() < 0.5),
        "the thumb is raised paint of the grid (base layer, IMM-V7)"
    );
    // Drag the thumb by 100 dp: the content scrolls by content/track.
    let (cx, cy) = (thumb.x + thumb.width * 0.5, thumb.y + thumb.height * 0.5);
    let mut down = DomEvent::new(DomEventKind::PointerDown {
        x: cx,
        y: cy,
        button: 0,
    });
    down.client_x = cx;
    down.client_y = cy;
    assert_eq!(root.handle_event(&down, rect), EventResponse::Consumed);
    assert_eq!(
        root.active_capture_widget(),
        Some(root.id()),
        "captures while dragging"
    );
    let mut mv = DomEvent::new(DomEventKind::PointerMove {
        x: cx + 100.0,
        y: cy,
    });
    mv.client_x = cx + 100.0;
    mv.client_y = cy;
    root.handle_event(&mv, rect);
    let g = grid_of(root.as_ref());
    let moved = g.scroll_x();
    assert!(
        moved > 100.0,
        "the content moves faster than the thumb: {moved}"
    );
    let after = g.horizontal_thumb().unwrap();
    assert!(
        (after.x - thumb.x - 100.0).abs() <= 1.0,
        "the thumb follows the pointer: {after:?}"
    );
    let mut up = DomEvent::new(DomEventKind::PointerUp {
        x: cx + 100.0,
        y: cy,
        button: 0,
    });
    up.client_x = cx + 100.0;
    up.client_y = cy;
    root.handle_event(&up, rect);
    assert_eq!(root.active_capture_widget(), None);
    // Without overflow there is no thumb.
    let mut narrow: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", flat(3)).with_horizontal_scroll(true));
    Frame::draw(&mut narrow, W, H);
    assert!(grid_of(narrow.as_ref()).horizontal_thumb().is_none());
}

#[test]
fn with_cell_builds_a_widget_per_mounted_row_with_the_node_id() {
    let built = Rc::new(Cell::new(0usize));
    let ids = Rc::new(std::cell::RefCell::new(Vec::new()));
    let (b, i) = (built.clone(), ids.clone());
    let cols = vec![
        Column::new("nome", "Item"),
        Column::new("v", "Valor").with_cell(move |node| {
            b.set(b.get() + 1);
            i.borrow_mut().push(node);
            Box::new(Md3Button::new(format!("#{node}"), ButtonVariant::Text))
        }),
    ];
    let mut root: Box<dyn Widget> = Box::new(Md3TreeGrid::new(cols, "nome", flat(4)));
    let frame = Frame::draw(&mut root, W, H);
    assert_eq!(built.get(), 4, "one widget per mounted row");
    let mut seen = ids.borrow().clone();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 4, "each row got its own node id");
    assert!(
        frame.text.iter().any(|t| t.text.starts_with('#')),
        "the custom widget is painted"
    );
    assert!(
        !frame.text.iter().any(|t| t.text == "0" || t.text == "1"),
        "the formatted value is replaced by the widget"
    );
}
