//! Drag and drop of nodes in the tree and the treegrid
//! (`with_drag_drop`: before, inside or after the target by where the row
//! is dropped; Ctrl+arrows by keyboard; auto-expand while hovering a
//! collapsed branch) and of rows in the data grid (`with_row_drag`,
//! Ctrl+Up/Down). The in-memory providers move the nodes; the callbacks
//! tell the owner.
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
use iron_engine_ui::widgets::data_grid::{CellValue, Column, Md3DataGrid, VecRowProvider};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{
    DropPosition, Md3TreeView, TreeDrop, TreeNode, VecTreeProvider,
};
use std::cell::RefCell;
use std::rc::Rc;

const W: f32 = 600.0;
const H: f32 = 480.0;

/// src/{main.rs, util/{a.rs}}, docs/{guia.md}, Cargo.toml
fn project() -> VecTreeProvider {
    VecTreeProvider::new(vec![
        TreeNode::new("src").with_children(vec![
            TreeNode::new("main.rs"),
            TreeNode::new("util").with_children(vec![TreeNode::new("a.rs")]),
        ]),
        TreeNode::new("docs").with_child(TreeNode::new("guia.md")),
        TreeNode::new("Cargo.toml"),
    ])
}

fn tree(root: &dyn Widget) -> &Md3TreeView {
    root.as_any().downcast_ref().expect("tree")
}

fn labels(t: &Md3TreeView) -> Vec<String> {
    (0..t.visible_len())
        .filter_map(|i| t.visible_label(i))
        .collect()
}

fn pointer(kind: DomEventKind, x: f32, y: f32) -> DomEvent {
    let mut e = DomEvent::new(kind);
    e.client_x = x;
    e.client_y = y;
    e
}

fn down(x: f32, y: f32) -> DomEvent {
    pointer(DomEventKind::PointerDown { x, y, button: 0 }, x, y)
}

fn mv(x: f32, y: f32) -> DomEvent {
    pointer(DomEventKind::PointerMove { x, y }, x, y)
}

fn up(x: f32, y: f32) -> DomEvent {
    pointer(DomEventKind::PointerUp { x, y, button: 0 }, x, y)
}

fn ctrl_key(code: KeyCode) -> DomEvent {
    let mut e = key(code.vk());
    if let DomEventKind::KeyDown { ctrl, .. } = &mut e.kind {
        *ctrl = true;
    }
    e
}

/// Drags visible row `from` and drops it `frac` of the way down row `to`.
fn drag_rows(
    root: &mut Box<dyn Widget>,
    rect: LayoutRect,
    from: LayoutRect,
    to: LayoutRect,
    frac: f32,
) {
    let (x0, y0) = (from.x + 60.0, from.y + from.height * 0.5);
    let (x1, y1) = (to.x + 60.0, to.y + to.height * frac);
    assert_eq!(
        root.handle_event(&down(x0, y0), rect),
        EventResponse::Handled
    );
    // Within the slop nothing happens yet (the treegrid may still note the hover).
    assert_ne!(
        root.handle_event(&mv(x0 + 2.0, y0 + 2.0), rect),
        EventResponse::Consumed
    );
    assert_eq!(root.active_capture_widget(), None);
    assert_eq!(
        root.handle_event(&mv(x0, y0 + 12.0), rect),
        EventResponse::Consumed
    );
    assert_eq!(
        root.active_capture_widget(),
        Some(root.id()),
        "captures past the slop"
    );
    root.handle_event(&mv(x1, y1), rect);
    assert_eq!(
        root.handle_event(&up(x1, y1), rect),
        EventResponse::Consumed
    );
    assert_eq!(root.active_capture_widget(), None);
}

#[test]
fn dropping_a_tree_row_inside_another_reparents_it() {
    let drops: Rc<RefCell<Vec<TreeDrop>>> = Rc::new(RefCell::new(Vec::new()));
    let seen = drops.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_height(H)
            .with_drag_drop(move |d| seen.borrow_mut().push(d)),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let t = tree(root.as_ref());
    assert_eq!(labels(t), ["src", "docs", "Cargo.toml"]);
    let (cargo, docs) = (t.row_rect(2), t.row_rect(1));
    drag_rows(&mut root, rect, cargo, docs, 0.5);
    let t = tree(root.as_ref());
    assert_eq!(
        labels(t),
        ["src", "docs", "guia.md", "Cargo.toml"],
        "docs opened and Cargo.toml is its last child"
    );
    assert_eq!(t.visible_level(3), Some(2));
    let recorded = drops.borrow().clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].position, DropPosition::Inside);
    // The click that ends the gesture does not select or activate.
    let r = root.handle_event(
        &pointer(DomEventKind::Click, docs.x + 60.0, docs.y + 20.0),
        rect,
    );
    assert_eq!(r, EventResponse::Consumed);
    assert_eq!(tree(root.as_ref()).visible_len(), 4, "nothing toggled");
    assert_idle(root.as_mut(), rect).expect("rests after the drop");
}

#[test]
fn dropping_before_and_after_reorders_siblings_and_a_descendant_is_refused() {
    let drops: Rc<RefCell<Vec<TreeDrop>>> = Rc::new(RefCell::new(Vec::new()));
    let seen = drops.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_height(H)
            .with_drag_drop(move |d| seen.borrow_mut().push(d)),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let (from, to) = {
        let t = tree(root.as_ref());
        (t.row_rect(2), t.row_rect(0))
    };
    // Cargo.toml before src.
    drag_rows(&mut root, rect, from, to, 0.1);
    assert_eq!(labels(tree(root.as_ref())), ["Cargo.toml", "src", "docs"]);
    // Cargo.toml after docs (bottom quarter).
    let (from, to) = {
        let t = tree(root.as_ref());
        (t.row_rect(0), t.row_rect(2))
    };
    drag_rows(&mut root, rect, from, to, 0.9);
    assert_eq!(labels(tree(root.as_ref())), ["src", "docs", "Cargo.toml"]);
    assert_eq!(drops.borrow().len(), 2);
    // Expand src and try to drop it inside its own child: no target, no drop.
    root.downcast_mut::<Md3TreeView>().unwrap().expand(0, true);
    Frame::draw(&mut root, W, H);
    let t = tree(root.as_ref());
    assert_eq!(labels(t), ["src", "main.rs", "util", "docs", "Cargo.toml"]);
    let (src, util) = (t.row_rect(0), t.row_rect(2));
    drag_rows(&mut root, rect, src, util, 0.5);
    assert_eq!(
        labels(tree(root.as_ref())),
        ["src", "main.rs", "util", "docs", "Cargo.toml"],
        "a node never lands inside its own descendant"
    );
    assert_eq!(drops.borrow().len(), 2, "no callback without a target");
}

#[test]
fn hovering_inside_a_collapsed_branch_expands_it_after_a_moment() {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_height(H)
            .with_drag_drop(|_| {}),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let t = tree(root.as_ref());
    let (cargo, src) = (t.row_rect(2), t.row_rect(0));
    let (x0, y0) = (cargo.x + 60.0, cargo.y + cargo.height * 0.5);
    root.handle_event(&down(x0, y0), rect);
    root.handle_event(&mv(x0, y0 - 12.0), rect);
    root.handle_event(&mv(src.x + 60.0, src.y + src.height * 0.5), rect);
    assert!(!root.tick_idle(), "an active drag ticks");
    for _ in 0..4 {
        assert!(root.tick(0.1), "the drag keeps the widget animating");
    }
    assert_eq!(tree(root.as_ref()).visible_len(), 3, "not yet: 0.4 s");
    for _ in 0..3 {
        root.tick(0.1);
    }
    assert_eq!(
        labels(tree(root.as_ref())),
        ["src", "main.rs", "util", "docs", "Cargo.toml"],
        "src opened after 0.6 s over it"
    );
    // The ghost and the target tint are in the overlay.
    let frame = Frame::draw(&mut root, W, H);
    assert!(frame.overlay_instances.len() >= 2, "ghost and mark painted");
    assert!(
        frame.overlay_text.iter().any(|t| t.text == "Cargo.toml"),
        "the ghost carries the label"
    );
    // Escape cancels.
    root.handle_event(&key(KeyCode::Escape.vk()), rect);
    assert_eq!(root.active_capture_widget(), None);
    assert_idle(root.as_mut(), rect).expect("rests after cancelling");
}

#[test]
fn ctrl_arrows_move_the_focused_node_by_keyboard() {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeView::new(project())
            .with_height(H)
            .with_drag_drop(|_| {}),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    // Focus is on src: Ctrl+Down puts it after docs.
    assert_eq!(
        root.handle_event(&ctrl_key(KeyCode::ArrowDown), rect),
        EventResponse::Consumed
    );
    assert_eq!(labels(tree(root.as_ref())), ["docs", "src", "Cargo.toml"]);
    assert_eq!(
        tree(root.as_ref()).focus_index(),
        1,
        "the focus follows the node"
    );
    // Ctrl+Right indents src into docs (its previous sibling).
    root.handle_event(&ctrl_key(KeyCode::ArrowRight), rect);
    let t = tree(root.as_ref());
    assert_eq!(labels(t), ["docs", "guia.md", "src", "Cargo.toml"]);
    assert_eq!(t.visible_level(2), Some(2));
    // Ctrl+Left outdents it back after docs.
    root.handle_event(&ctrl_key(KeyCode::ArrowLeft), rect);
    assert_eq!(
        labels(tree(root.as_ref())),
        ["docs", "guia.md", "src", "Cargo.toml"]
    );
    assert_eq!(tree(root.as_ref()).visible_level(2), Some(1));
    // Ctrl+Up at the top is a no-op that is still consumed.
    root.handle_event(&ctrl_key(KeyCode::ArrowUp), rect);
    root.handle_event(&ctrl_key(KeyCode::ArrowUp), rect);
    assert_eq!(
        labels(tree(root.as_ref())),
        ["src", "docs", "guia.md", "Cargo.toml"]
    );
    assert_eq!(
        root.handle_event(&ctrl_key(KeyCode::ArrowUp), rect),
        EventResponse::Consumed
    );
    assert_eq!(
        labels(tree(root.as_ref())),
        ["src", "docs", "guia.md", "Cargo.toml"]
    );
}

#[test]
fn the_treegrid_drags_rows_and_moves_them_by_keyboard() {
    let drops: Rc<RefCell<Vec<TreeDrop>>> = Rc::new(RefCell::new(Vec::new()));
    let seen = drops.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(
            vec![Column::new("nome", "Item"), Column::new("v", "Valor")],
            "nome",
            project(),
        )
        .with_drag_drop(move |d| seen.borrow_mut().push(d)),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let g = root.downcast_ref::<Md3TreeGrid>().unwrap();
    assert_eq!(g.cell_text(2, 0), "Cargo.toml");
    let (cargo, src) = (g.row_rect(2).unwrap(), g.row_rect(0).unwrap());
    drag_rows(&mut root, rect, cargo, src, 0.1);
    let g = root.downcast_ref::<Md3TreeGrid>().unwrap();
    assert_eq!(g.cell_text(0, 0), "Cargo.toml", "dropped before src");
    assert_eq!(g.cell_text(1, 0), "src");
    assert_eq!(drops.borrow().len(), 1);
    assert_eq!(g.focus_cell().0, 1, "the moved row keeps the focus");
    // Ctrl+Down moves it after src.
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    root.handle_event(&ctrl_key(KeyCode::ArrowDown), rect);
    let g = root.downcast_ref::<Md3TreeGrid>().unwrap();
    assert_eq!(g.cell_text(0, 0), "src");
    assert_eq!(g.cell_text(1, 0), "Cargo.toml");
    assert_eq!(drops.borrow().len(), 2);
    assert_idle(root.as_mut(), rect).expect("rests after moving");
}

fn grid_rows(n: usize) -> VecRowProvider {
    VecRowProvider::new(
        ["id", "nome"],
        (0..n)
            .map(|i| {
                vec![
                    CellValue::Integer(i as i64),
                    CellValue::Text(format!("Cliente {i}")),
                ]
            })
            .collect(),
    )
}

fn grid(root: &dyn Widget) -> &Md3DataGrid {
    root.as_any().downcast_ref().expect("grid")
}

#[test]
fn the_data_grid_drags_a_row_vertically_and_keeps_the_range_sideways() {
    let moves: Rc<RefCell<Vec<(usize, usize)>>> = Rc::new(RefCell::new(Vec::new()));
    let seen = moves.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            vec![Column::new("id", "Código"), Column::new("nome", "Nome")],
            grid_rows(8),
        )
        .with_height(H)
        .with_row_drag(move |from, to| seen.borrow_mut().push((from, to))),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let g = grid(root.as_ref());
    let body = g.body().expect("body");
    let (r3, r1) = (body.item_rect(3), body.item_rect(1));
    let (x0, y0) = (r3.x + 200.0, r3.y + r3.height * 0.5);
    assert_eq!(
        root.handle_event(&down(x0, y0), rect),
        EventResponse::Handled
    );
    assert_eq!(
        root.active_capture_widget(),
        None,
        "a press alone does not capture"
    );
    // Vertical past the slop: a row drag; drop on the top half of row 1.
    root.handle_event(&mv(x0, y0 - 12.0), rect);
    assert_eq!(root.active_capture_widget(), Some(root.id()));
    root.handle_event(&mv(x0, r1.y + 4.0), rect);
    let frame = Frame::draw(&mut root, W, H);
    // The drop line is raised paint of the grid (base layer, IMM-V7).
    assert!(
        frame
            .instances
            .iter()
            .any(|i| (i.bounds[1] + 1.0 - r1.y).abs() < 0.6 && i.bounds[3] <= 2.5),
        "a line marks the landing row"
    );
    root.handle_event(&up(x0, r1.y + 4.0), rect);
    let g = grid(root.as_ref());
    assert_eq!(g.cell_text(1, 1), "Cliente 3", "row 3 landed at index 1");
    assert_eq!(g.cell_text(2, 1), "Cliente 1");
    assert_eq!(moves.borrow().as_slice(), &[(3, 1)]);
    assert_eq!(
        g.focus_cell().0,
        2,
        "focus follows the moved row (aria row 2)"
    );

    // Mostly sideways: the cell range selection, no move.
    let body = g.body().expect("body");
    let r5 = body.item_rect(5);
    let (x0, y0) = (r5.x + 40.0, r5.y + r5.height * 0.5);
    root.handle_event(&down(x0, y0), rect);
    root.handle_event(&mv(x0 + 220.0, y0 + 2.0), rect);
    root.handle_event(&up(x0 + 220.0, y0 + 2.0), rect);
    let g = grid(root.as_ref());
    assert_eq!(g.cell_text(5, 1), "Cliente 5", "nothing moved");
    assert_eq!(moves.borrow().len(), 1);

    // Ctrl+Down moves the focused row (row 5, aria 6) one down.
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert_eq!(
        root.handle_event(&ctrl_key(KeyCode::ArrowDown), rect),
        EventResponse::Consumed
    );
    let g = grid(root.as_ref());
    assert_eq!(g.cell_text(6, 1), "Cliente 5");
    assert_eq!(g.cell_text(5, 1), "Cliente 6");
    assert_eq!(moves.borrow().last(), Some(&(5, 6)));
    assert_idle(root.as_mut(), rect).expect("rests after moving");
}

#[test]
fn a_sorted_grid_does_not_drag_rows() {
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            vec![
                Column::new("id", "Código").with_sortable(true),
                Column::new("nome", "Nome"),
            ],
            grid_rows(6),
        )
        .with_height(H)
        .with_row_drag(|_, _| {}),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    root.downcast_mut::<Md3DataGrid>()
        .unwrap()
        .toggle_sort(0, false);
    Frame::draw(&mut root, W, H);
    let g = grid(root.as_ref());
    let body = g.body().expect("body");
    let (r3, r1) = (body.item_rect(3), body.item_rect(1));
    let (x0, y0) = (r3.x + 200.0, r3.y + r3.height * 0.5);
    root.handle_event(&down(x0, y0), rect);
    root.handle_event(&mv(x0, y0 - 12.0), rect);
    root.handle_event(&mv(x0, r1.y + 4.0), rect);
    root.handle_event(&up(x0, r1.y + 4.0), rect);
    let g = grid(root.as_ref());
    assert_eq!(
        g.cell_text(3, 1),
        "Cliente 3",
        "the provider order is untouched"
    );
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    root.handle_event(&ctrl_key(KeyCode::ArrowDown), rect);
    let g = grid(root.as_ref());
    assert_eq!(
        g.cell_text(0, 1),
        "Cliente 0",
        "Ctrl+Down moves nothing while sorted"
    );
    assert_eq!(g.cell_text(1, 1), "Cliente 1");
}

/// A node dragged out of the tree lands on a drop target beside it: the
/// target gets the node, the tree moves nothing and hears the end.
#[test]
fn a_tree_node_drops_on_a_target_outside_the_tree() {
    use iron_engine_ui::core::coords::LogicalPoint;
    use iron_engine_ui::core::drag_drop::{drag_active, drag_snapshot, DragEffect};
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::widgets::tree_view::TreeNodeDrag;

    let moves: Rc<RefCell<Vec<TreeDrop>>> = Rc::default();
    let taken: Rc<RefCell<Vec<(String, DragEffect)>>> = Rc::default();
    let (seen, got) = (moves.clone(), taken.clone());
    let tree_view = Md3TreeView::new(project())
        .with_height(240.0)
        .with_drag_drop(move |d| seen.borrow_mut().push(d));
    let tree_id = tree_view.id();
    let bin = Md3DropTarget::new(Md3Text::new("Bin"))
        .with_layout_style(
            FlexDivStyle::col()
                .with_width(CssValue::Dp(240.0))
                .with_height(CssValue::Dp(80.0)),
        )
        .with_on_drop(move |node: &TreeNodeDrag, info: DropInfo| {
            assert_eq!(node.tree, tree_id);
            assert_eq!(info.source, Some(tree_id));
            got.borrow_mut().push((node.label.clone(), info.effect));
        });
    let bin_id = bin.id();
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(tree_view).with_child(bin));
    let frame = Frame::draw(&mut root, W, H);
    let mut manager = InteractionManager::new();
    let tree_box = frame.boxes[&tree_id];
    let bin_box = frame.boxes[&bin_id];
    let row = iron_engine_ui::core::widget::find_widget(root.as_ref(), tree_id)
        .and_then(|w| w.as_any().downcast_ref::<Md3TreeView>())
        .map(|t| t.row_rect(2))
        .expect("the tree");
    assert!(tree_box.contains_point(row.x + 60.0, row.y + 4.0));

    let press = LogicalPoint::new(row.x + 60.0, row.y + row.height * 0.5);
    manager.on_pointer_down(press, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_cursor_moved(
        LogicalPoint::new(press.x, press.y + 12.0),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    let drag = drag_snapshot().expect("the tree started the session");
    assert_eq!(drag.source, Some(tree_id));
    assert_eq!(drag.label, "Cargo.toml");

    // Over a row of the tree the tree itself is the target.
    let docs = LogicalPoint::new(press.x, row.y - row.height * 0.5);
    manager.on_cursor_moved(docs, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(drag_snapshot().unwrap().target, Some(tree_id));

    let over_bin = LogicalPoint::new(bin_box.x + 40.0, bin_box.y + 40.0);
    manager.on_cursor_moved(over_bin, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(drag_snapshot().unwrap().target, Some(bin_id));
    manager.on_pointer_up(over_bin, 0, &frame.hits, &mut root, &frame.boxes);

    assert_eq!(
        *taken.borrow(),
        [("Cargo.toml".to_owned(), DragEffect::Move)]
    );
    assert!(moves.borrow().is_empty(), "the tree moved nothing");
    assert!(!drag_active());
    let t = iron_engine_ui::core::widget::find_widget(root.as_ref(), tree_id)
        .and_then(|w| w.as_any().downcast_ref::<Md3TreeView>())
        .unwrap();
    assert_eq!(labels(t), ["src", "docs", "Cargo.toml"]);

    // The same gesture ending on a row is still the tree's own move.
    manager.on_pointer_down(press, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_cursor_moved(
        LogicalPoint::new(press.x, press.y + 12.0),
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    manager.on_cursor_moved(docs, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(docs, 0, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(moves.borrow().len(), 1);
    assert_eq!(moves.borrow()[0].position, DropPosition::Inside);
    assert_eq!(taken.borrow().len(), 1);
    assert!(!drag_active());
}
