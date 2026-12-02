//! A dirty container asks only its dirty children for a layout; the
//! clean ones keep the nodes they had, without being called (the contract a
//! clean container already had). The boxes stay the ones a
//! layout from scratch gives.

use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::dirty::{Dirty, DirtyFlags, Retained},
    core::widget::layout_widget_tree,
    css::{
        flexbox::FlexDivStyle,
        values::{CssContext, CssValue},
    },
    layout::{LayoutEngine, LayoutRect, NodeId, Point},
    prelude::*,
};
use std::cell::Cell;
use std::rc::Rc;

/// A box of a given width that counts how often it is asked for a layout.
#[derive(Debug)]
struct Probe {
    id: WidgetId,
    retained: Retained,
    width: Rc<Cell<f32>>,
    calls: Rc<Cell<u32>>,
}

/// Writes the probe's width from outside and marks it, as a setter does.
struct Handle {
    flags: DirtyFlags,
    width: Rc<Cell<f32>>,
}

impl Handle {
    fn set_width(&self, width: f32) {
        self.width.set(width);
        self.flags.mark(Dirty::LAYOUT | Dirty::PAINT);
    }
}

fn probe(width: f32, calls: &Rc<Cell<u32>>) -> (Probe, Handle) {
    let retained = Retained::new();
    let width = Rc::new(Cell::new(width));
    let handle = Handle {
        flags: retained.handle(),
        width: width.clone(),
    };
    let probe = Probe {
        id: WidgetId::next(),
        retained,
        width,
        calls: calls.clone(),
    };
    (probe, handle)
}

impl Widget for Probe {
    iron_engine_ui::retained_leaf!(retained);
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.calls.set(self.calls.get() + 1);
        let style = FlexDivStyle::row()
            .with_width(CssValue::Px(self.width.get()))
            .with_height(CssValue::Px(20.0));
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

const N: usize = 50;

struct Page {
    root: Box<dyn Widget>,
    handles: Vec<Handle>,
    calls: Rc<Cell<u32>>,
}

fn page() -> Page {
    let calls = Rc::new(Cell::new(0));
    let mut col = FlexContainer::col();
    let mut handles = Vec::new();
    for i in 0..N {
        let (p, h) = probe(40.0 + i as f32, &calls);
        handles.push(h);
        col.add_child(p);
    }
    Page {
        root: Box::new(col),
        handles,
        calls,
    }
}

fn boxes(page: &mut Page, engine: &mut LayoutEngine) -> Vec<LayoutRect> {
    let ctx = CssContext::new(800.0, 600.0);
    let root = layout_widget_tree(&mut page.root, engine, &ctx, 800.0, 600.0);
    let origin = engine
        .get_layout_rect(root, Point { x: 0.0, y: 0.0 })
        .unwrap_or_default();
    let at = Point {
        x: origin.x,
        y: origin.y,
    };
    let mut boxes = vec![origin];
    let mut index = 0;
    while let Some(node) = engine.child_at(root, index) {
        boxes.push(engine.get_layout_rect(node, at).unwrap_or_default());
        // One level down too (the nested row of the last test).
        let child_at = boxes.last().map(|r| Point { x: r.x, y: r.y }).unwrap_or(at);
        let mut inner = 0;
        while let Some(grand) = engine.child_at(node, inner) {
            boxes.push(engine.get_layout_rect(grand, child_at).unwrap_or_default());
            inner += 1;
        }
        index += 1;
    }
    boxes
}

#[test]
fn a_dirty_column_asks_only_its_dirty_child() {
    let mut page = page();
    let mut engine = LayoutEngine::new();
    let _ = boxes(&mut page, &mut engine);
    let _ = boxes(&mut page, &mut engine);
    page.calls.set(0);
    if let Some(h) = page.handles.get(7) {
        h.set_width(300.0);
    }
    let _ = boxes(&mut page, &mut engine);
    assert_eq!(
        page.calls.get(),
        1,
        "only the child that changed is asked for a layout"
    );
}

#[test]
fn the_boxes_after_a_partial_layout_are_the_ones_from_scratch() {
    for changed in [0, 7, N - 1] {
        let mut page = page();
        let mut engine = LayoutEngine::new();
        let _ = boxes(&mut page, &mut engine);
        if let Some(h) = page.handles.get(changed) {
            h.set_width(300.0);
        }
        let partial = boxes(&mut page, &mut engine);
        // The same page laid out by a fresh engine, with nothing to reuse.
        let mut fresh = LayoutEngine::new();
        let scratch = boxes(&mut page, &mut fresh);
        assert_eq!(partial, scratch, "child {changed} changed");
        assert_eq!(
            partial.get(changed + 1).map(|r| r.width),
            Some(300.0),
            "the change is laid out"
        );
    }
}

#[test]
fn a_child_that_claims_more_nodes_keeps_the_ones_after_it_right() {
    // A dirty child that claims a different number of nodes shifts every
    // span after it: they cannot be reused and are laid out again.
    let mut page = page();
    let calls = Rc::new(Cell::new(0));
    let mut inner = FlexContainer::row();
    inner.add_child(probe(10.0, &calls).0);
    if let Some(c) = page.root.as_any_mut().downcast_mut::<FlexContainer>() {
        c.add_child(inner);
    }
    let mut engine = LayoutEngine::new();
    let _ = boxes(&mut page, &mut engine);
    let _ = boxes(&mut page, &mut engine);
    // The nested row is the last child: give it one more node, then move
    // it to the front so every span after it shifts.
    if let Some(row) = page
        .root
        .children_mut()
        .last_mut()
        .and_then(|w| w.as_any_mut().downcast_mut::<FlexContainer>())
    {
        row.add_child(probe(12.0, &calls).0);
    }
    let partial = boxes(&mut page, &mut engine);
    let mut fresh = LayoutEngine::new();
    let scratch = boxes(&mut page, &mut fresh);
    assert_eq!(partial, scratch);
    // A child in the middle grows a node too.
    if let Some(h) = page.handles.get(10) {
        h.set_width(120.0);
    }
    let partial = boxes(&mut page, &mut engine);
    let mut fresh = LayoutEngine::new();
    let scratch = boxes(&mut page, &mut fresh);
    assert_eq!(partial, scratch);
}
