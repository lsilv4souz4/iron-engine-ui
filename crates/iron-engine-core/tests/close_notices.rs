//! Close notices climb from the closed component to its ancestors, up to the
//! nearest close boundary.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_core::core::close::{
    announce_close, deliver_close_notices, has_pending_close_notices, on_close_notice,
    remove_close_observer, CloseNotice, ClosePropagation, CloseReach, CloseReason,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

type Log = Rc<RefCell<Vec<u64>>>;

#[derive(Debug)]
struct Node {
    id: WidgetId,
    boundary: bool,
    stop: bool,
    log: Log,
    children: Vec<Box<dyn Widget>>,
}

impl Node {
    fn leaf(id: u64, log: &Log, children: Vec<Box<dyn Widget>>) -> Box<dyn Widget> {
        Box::new(Self {
            id: WidgetId(id),
            boundary: false,
            stop: false,
            log: log.clone(),
            children,
        })
    }
    fn boundary(id: u64, log: &Log, children: Vec<Box<dyn Widget>>) -> Box<dyn Widget> {
        Box::new(Self {
            id: WidgetId(id),
            boundary: true,
            stop: false,
            log: log.clone(),
            children,
        })
    }
    fn stopper(id: u64, log: &Log, children: Vec<Box<dyn Widget>>) -> Box<dyn Widget> {
        Box::new(Self {
            id: WidgetId(id),
            boundary: false,
            stop: true,
            log: log.clone(),
            children,
        })
    }
}

impl Widget for Node {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        _: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        engine.new_leaf_node(iron_engine_core::layout::LayoutStyle::default())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
    fn on_descendant_closed(&mut self, _: &CloseNotice) -> ClosePropagation {
        self.log.borrow_mut().push(self.id.0);
        if self.stop {
            ClosePropagation::Stop
        } else {
            ClosePropagation::Continue
        }
    }
    fn is_close_boundary(&self) -> bool {
        self.boundary
    }
}

/// app(1) > dock(2, boundary) > split(3) > tabs(4) > panel(5)
fn tree(log: &Log) -> Box<dyn Widget> {
    let panel = Node::leaf(5, log, Vec::new());
    let tabs = Node::leaf(4, log, vec![panel]);
    let split = Node::leaf(3, log, vec![tabs]);
    let dock = Node::boundary(2, log, vec![split]);
    Node::leaf(1, log, vec![dock])
}

fn close(root: &mut Box<dyn Widget>, reach: CloseReach) -> usize {
    announce_close(CloseNotice::new(WidgetId(5), CloseReason::User).with_reach(reach));
    assert!(has_pending_close_notices());
    let n = deliver_close_notices(root.as_mut());
    assert!(!has_pending_close_notices());
    n
}

#[test]
fn ancestors_hear_it_nearest_first_up_to_the_dock() {
    let log = Log::default();
    let mut root = tree(&log);
    assert_eq!(close(&mut root, CloseReach::Ancestors), 1);
    assert_eq!(*log.borrow(), vec![4, 3, 2]);
}

#[test]
fn parent_reach_tells_only_the_parent() {
    let log = Log::default();
    let mut root = tree(&log);
    close(&mut root, CloseReach::Parent);
    assert_eq!(*log.borrow(), vec![4]);
}

#[test]
fn boundary_reach_tells_only_the_dock() {
    let log = Log::default();
    let mut root = tree(&log);
    close(&mut root, CloseReach::Boundary);
    assert_eq!(*log.borrow(), vec![2]);
}

#[test]
fn an_ancestor_can_stop_the_climb() {
    let log = Log::default();
    let panel = Node::leaf(5, &log, Vec::new());
    let tabs = Node::stopper(4, &log, vec![panel]);
    let mut root = Node::boundary(2, &log, vec![tabs]);
    close(&mut root, CloseReach::Ancestors);
    assert_eq!(*log.borrow(), vec![4]);
}

#[test]
fn observers_see_every_notice_even_without_a_source() {
    let log = Log::default();
    let mut root = tree(&log);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let id = on_close_notice(move |n| sink.borrow_mut().push(n.source.0));
    announce_close(CloseNotice::new(WidgetId(99), CloseReason::Programmatic));
    deliver_close_notices(root.as_mut());
    assert!(log.borrow().is_empty());
    assert_eq!(*seen.borrow(), vec![99]);
    assert!(remove_close_observer(id));
}

#[test]
fn an_empty_queue_does_nothing() {
    let log = Log::default();
    let mut root = tree(&log);
    assert_eq!(deliver_close_notices(root.as_mut()), 0);
    assert!(log.borrow().is_empty());
}
