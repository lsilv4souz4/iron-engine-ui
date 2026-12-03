//! The widgets a `DynamicView` builds get their ids
//! from the view's id and their order in the build, not from the global
//! counter. A rebuild, whenever it runs (inside or outside the app's own
//! build step, with other widgets created in between), gives the same ids,
//! so focus, hover and animations keyed by id survive without the app
//! numbering its buttons by hand.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::widget::{RenderOutput, Widget, WidgetId};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::DynamicView;
use std::collections::HashMap;

#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>) {
        self.p.clear();
        self.text.clear();
        self.op.clear();
        self.ot.clear();
        self.hits.clear();
        self.boxes.clear();
        let mut out = RenderOutput::new(
            &mut self.p,
            &mut self.text,
            &mut self.op,
            &mut self.ot,
            &mut self.hits,
            &mut self.boxes,
        );
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(500.0, 400.0),
            &ThemeManager::default(),
            500.0,
            400.0,
            &mut out,
        );
    }
}

fn panel(_: &u32) -> Vec<Box<dyn Widget>> {
    vec![
        Box::new(Md3Button::new("Cut", ButtonVariant::Filled)),
        Box::new(Md3Button::new("Paste", ButtonVariant::Outlined)),
        Box::new(Md3TextField::new("Title")),
    ]
}

/// Ids of the children of the view that is child `index` of `root`.
fn ids(root: &dyn Widget, index: usize) -> Vec<WidgetId> {
    root.children()[index]
        .children()
        .iter()
        .map(|w| w.id())
        .collect()
}

#[test]
fn a_rebuilt_view_gives_its_widgets_the_same_ids() {
    let page = Signal::new(0_u32);
    let view = DynamicView::new(move || page.get(), panel);
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(view));
    let mut f = Frame::default();
    f.draw(&mut root);
    let before = ids(root.as_ref(), 0);
    assert_eq!(before.len(), 3);
    assert!(
        before.iter().all(|id| id.is_keyed()),
        "ids derived from the view, not counted: {before:?}"
    );
    page.set(1);
    // The app creates other widgets between the two builds (another view,
    // a dialog, a menu): they must not shift the ids of this one.
    let _elsewhere = Md3Button::new("Other", ButtonVariant::Text);
    f.draw(&mut root);
    assert_eq!(ids(root.as_ref(), 0), before, "same ids after the rebuild");
}

#[test]
fn two_views_with_the_same_builder_give_different_ids() {
    let (a, b) = (Signal::new(0_u32), Signal::new(0_u32));
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(DynamicView::new(move || a.get(), panel))
            .with_child(DynamicView::new(move || b.get(), panel)),
    );
    let mut f = Frame::default();
    f.draw(&mut root);
    let (first, second) = (ids(root.as_ref(), 0), ids(root.as_ref(), 1));
    assert!(
        first.iter().all(|id| !second.contains(id)),
        "two views never share an id: {first:?} {second:?}"
    );
}

/// A view inside a rebuilt view: the inner view keeps its id, so its own
/// children keep theirs too.
#[test]
fn a_nested_view_keeps_its_ids_through_the_outer_rebuild() {
    let outer = Signal::new(0_u32);
    let inner = Signal::new(0_u32);
    let view = DynamicView::new(
        move || outer.get(),
        move |_| vec![Box::new(DynamicView::new(move || inner.get(), panel)) as Box<dyn Widget>],
    );
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(view));
    let mut f = Frame::default();
    f.draw(&mut root);
    let inner_view = root.children()[0].children()[0].id();
    let before: Vec<WidgetId> = root.children()[0].children()[0]
        .children()
        .iter()
        .map(|w| w.id())
        .collect();
    outer.set(1);
    f.draw(&mut root);
    assert_eq!(root.children()[0].children()[0].id(), inner_view);
    let after: Vec<WidgetId> = root.children()[0].children()[0]
        .children()
        .iter()
        .map(|w| w.id())
        .collect();
    assert_eq!(after, before);
}

fn key_down(key_code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

/// The case of an app that rebuilds its view on every change: a button
/// focused by the user, then its view rebuilt
/// by the app, without `with_id`. The focus stays on the (new) button and
/// nothing is reported as lost.
#[test]
fn a_focused_button_built_by_a_view_keeps_the_focus_after_a_rebuild() {
    let page = Signal::new(0_u32);
    let view = DynamicView::new(move || page.get(), panel).with_name("painel-foco");
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(view));
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let focused = m.focused_widget.expect("Tab focuses the first button");
    assert_eq!(focused, ids(root.as_ref(), 0)[0]);
    page.set(1);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(m.focused_widget, Some(focused), "focus kept by id");
    let lost: Vec<String> = iron_engine_runtime::observe::faults()
        .into_iter()
        .filter(|f| f.kind == "focus_lost_on_rebuild" && f.message.contains(&focused.0.to_string()))
        .map(|f| f.message)
        .collect();
    assert!(lost.is_empty(), "{lost:?}");
}
