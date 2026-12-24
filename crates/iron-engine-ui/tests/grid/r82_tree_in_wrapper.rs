//! A tree inside a panel written by the app. Such a panel often keeps
//! its child in a field and hands it the events with the child's rect, but
//! does not expose it through `children_mut` nor forward
//! `update_layout_boxes`. The tree hit-tested against the box that call
//! delivers, so every click missed (a button, which uses the rect of the
//! event, worked). The tree now takes the rect of the event when no box was
//! ever delivered, and reports the wrapper as a fault.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;
use support::*;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::tree_view::{Md3TreeView, TreeNode, VecTreeProvider};
use std::cell::RefCell;
use std::rc::Rc;

const W: f32 = 320.0;
const H: f32 = 400.0;

fn project() -> VecTreeProvider {
    VecTreeProvider::new(vec![
        TreeNode::new("src").with_child(TreeNode::new("main.rs")),
        TreeNode::new("docs"),
        TreeNode::new("Cargo.toml"),
    ])
}

fn tree(activated: &Rc<RefCell<Vec<String>>>) -> Md3TreeView {
    let seen = activated.clone();
    Md3TreeView::new(project())
        .with_height(H)
        .with_on_activate(move |node| seen.borrow_mut().push(format!("{node:?}")))
}

fn click(x: f32, y: f32) -> DomEvent {
    let mut e = DomEvent::new(DomEventKind::Click);
    e.client_x = x;
    e.client_y = y;
    e
}

/// A panel of the app: it lays out, paints and hands events to its child,
/// and nothing else.
#[derive(Debug)]
struct Shell {
    id: WidgetId,
    child: Box<dyn Widget>,
}

impl Widget for Shell {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        self.child.laid_out(e, c)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_ui::render::instance::GpuPrimitiveInstance>,
    ) {
        self.child.render(rect, clip, theme, out);
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.child.handle_event(event, rect)
    }
}

#[test]
fn r82_tree_alone_takes_the_click_as_before() {
    let activated = Rc::new(RefCell::new(Vec::new()));
    let mut root: Box<dyn Widget> = Box::new(tree(&activated));
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let row = root
        .as_any()
        .downcast_ref::<Md3TreeView>()
        .expect("tree")
        .row_rect(1);
    let response = root.handle_event(&click(row.x + 60.0, row.y + row.height * 0.5), rect);
    assert_ne!(response, EventResponse::Ignored);
    assert_eq!(activated.borrow().len(), 1);
}

#[test]
fn r82_tree_in_an_app_panel_takes_the_click() {
    let activated = Rc::new(RefCell::new(Vec::new()));
    let mut root: Box<dyn Widget> = Box::new(Shell {
        id: WidgetId::next(),
        child: Box::new(tree(&activated)),
    });
    let _ = Frame::draw(&mut root, W, H);
    // The panel gives its child the whole area, 24 dp down from the top.
    let rect = LayoutRect::new(0.0, 24.0, W, H);
    // Second row: one row height below the top of the tree.
    let row_h = {
        let alone = tree(&Rc::new(RefCell::new(Vec::new())));
        let mut alone: Box<dyn Widget> = Box::new(alone);
        let _ = Frame::draw(&mut alone, W, H);
        alone
            .as_any()
            .downcast_ref::<Md3TreeView>()
            .expect("tree")
            .row_rect(0)
            .height
    };
    let before = iron_engine_ui::observe::faults().len();
    let response = root.handle_event(&click(60.0, rect.y + row_h * 1.5), rect);
    assert_ne!(
        response,
        EventResponse::Ignored,
        "the click reaches the row"
    );
    assert_eq!(activated.borrow().len(), 1, "the second row is activated");
    // A second click, on the first row.
    root.handle_event(&click(60.0, rect.y + row_h * 0.5), rect);
    assert_eq!(activated.borrow().len(), 2);
    assert_ne!(activated.borrow()[0], activated.borrow()[1]);
    // The wrapper is named once, so the app can fix it.
    let faults = iron_engine_ui::observe::faults();
    let mine: Vec<_> = faults
        .iter()
        .skip(before)
        .filter(|f| f.kind == "layout_boxes_not_delivered")
        .collect();
    assert_eq!(mine.len(), 1, "{faults:?}");
    assert!(mine.iter().all(|f| !f.message.contains("  ")), "{mine:?}");
}
