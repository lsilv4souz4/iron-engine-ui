//! The drag session routed over two windows. No native window exists in a
//! test, so the routing function is driven with the trees of two windows and
//! the place the host would have found for the pointer.

use super::shared_drag::{route, DragPlace, DragStep, DragTree};
use super::*;
use iron_components::widgets::{Md3DragSource, Md3DropTarget};
use iron_engine_core::core::drag_drop::{drag_active, drag_session, DragData};
use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::RefCell;
use std::rc::Rc;

const SOURCE: WidgetId = WidgetId(9_200_001);
const NEAR: WidgetId = WidgetId(9_200_002);
const FAR: WidgetId = WidgetId(9_200_003);

type Log = Rc<RefCell<Vec<String>>>;

struct Tree {
    id: WindowId,
    manager: InteractionManager,
    root: Box<dyn Widget>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}

impl Tree {
    fn new(id: u64, root: impl Widget + 'static) -> Self {
        let mut root: Box<dyn Widget> = Box::new(root);
        let theme = ThemeManager::default();
        let mut engine = LayoutEngine::new();
        let (mut main, mut text, mut overlay, mut overlay_text) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
        iron_engine_core::core::widget::render_widget_tree(
            &mut root,
            &mut engine,
            &iron_engine_core::css::values::CssContext::new(800.0, 600.0),
            &theme,
            800.0,
            600.0,
            &mut iron_engine_core::core::widget::RenderOutput::new(
                &mut main,
                &mut text,
                &mut overlay,
                &mut overlay_text,
                &mut hits,
                &mut boxes,
            ),
        );
        Self {
            id: WindowId::from(id),
            manager: InteractionManager::new(),
            root,
            hits,
            boxes,
        }
    }
    fn center(&self, id: WidgetId) -> LogicalPoint {
        let r = self.boxes.get(&id).copied().unwrap_or_default();
        LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5)
    }
    fn borrow(&mut self) -> DragTree<'_> {
        DragTree {
            id: self.id,
            manager: &mut self.manager,
            root: &mut self.root,
            hits: &self.hits,
            boxes: &self.boxes,
        }
    }
}

/// A box big enough to aim at.
fn sized() -> iron_engine_core::css::flexbox::FlexDivStyle {
    iron_engine_core::css::flexbox::FlexDivStyle::col()
        .with_width(iron_engine_core::css::values::CssValue::Dp(240.0))
        .with_height(iron_engine_core::css::values::CssValue::Dp(48.0))
}

fn target(id: WidgetId, name: &'static str, log: &Log) -> Md3DropTarget {
    let (hover, drop) = (log.clone(), log.clone());
    Md3DropTarget::new(iron_components::widgets::Md3Text::new(name))
        .with_id(id)
        .with_layout_style(sized())
        .with_on_hover(move |on| hover.borrow_mut().push(format!("{name} hover {on}")))
        .with_on_drop(move |value: &u32, _| drop.borrow_mut().push(format!("{name} drop {value}")))
}

fn windows(log: &Log) -> (Tree, Tree) {
    let ended = log.clone();
    let first = Tree::new(
        1,
        FlexContainer::col()
            .with_child(
                Md3DragSource::new(iron_components::widgets::Md3Text::new("Clip"))
                    .with_id(SOURCE)
                    .with_layout_style(sized())
                    .with_data(|| DragData::new(42_u32).with_label("Clip"))
                    .with_on_drag_end(move |dropped| {
                        ended.borrow_mut().push(format!("end {dropped}"));
                    }),
            )
            .with_child(target(NEAR, "near", log)),
    );
    let second = Tree::new(2, FlexContainer::col().with_child(target(FAR, "far", log)));
    (first, second)
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

/// Starts the drag in the first window and brings it over its own target.
fn start(first: &mut Tree) {
    let at = first.center(SOURCE);
    first
        .manager
        .on_pointer_down(at, 0, &first.hits, &mut first.root, &first.boxes);
    for dx in [2.0, 12.0] {
        first.manager.on_cursor_moved(
            LogicalPoint::new(at.x + dx, at.y),
            &first.hits,
            &mut first.root,
            &first.boxes,
        );
    }
    let near = first.center(NEAR);
    first
        .manager
        .on_cursor_moved(near, &first.hits, &mut first.root, &first.boxes);
}

#[test]
fn a_drag_leaves_its_window_enters_another_and_drops_there() {
    let log = Log::default();
    let (mut first, mut second) = windows(&log);
    let signals = drag_session();
    start(&mut first);
    assert_eq!(take(&log), ["near hover true"]);
    let (source, other) = (first.id, second.id);
    let far = second.center(FAR);

    // The pointer is over the second window: the first lets go, then the
    // second is asked; both repaint (the preview changes window).
    let repaint = route(
        &mut [first.borrow(), second.borrow()],
        Some(source),
        DragPlace::Window(other, far),
        DragStep::Move,
    );
    assert_eq!(take(&log), ["near hover false", "far hover true"]);
    assert_eq!(repaint, [source, other]);
    assert_eq!(signals.target.get(), Some(FAR));
    assert!(first.manager.drag_elsewhere());
    // The source window's own move asks nothing of its tree meanwhile.
    let near = first.center(NEAR);
    first
        .manager
        .on_cursor_moved(near, &first.hits, &mut first.root, &first.boxes);
    assert!(take(&log).is_empty());
    assert_eq!(signals.target.get(), Some(FAR));

    // Back over the source's window: the second lets go and the first
    // routes its own tree again.
    let repaint = route(
        &mut [first.borrow(), second.borrow()],
        Some(source),
        DragPlace::Source,
        DragStep::Move,
    );
    assert_eq!(repaint, [other]);
    first
        .manager
        .on_cursor_moved(near, &first.hits, &mut first.root, &first.boxes);
    assert_eq!(take(&log), ["far hover false", "near hover true"]);

    // Released over the second window: it gets the drop, then the source's
    // window ends the session with its own release.
    route(
        &mut [first.borrow(), second.borrow()],
        Some(source),
        DragPlace::Window(other, far),
        DragStep::Release,
    );
    first
        .manager
        .on_pointer_up(near, 0, &first.hits, &mut first.root, &first.boxes);
    assert_eq!(
        take(&log),
        [
            "near hover false",
            "far hover true",
            "far hover false",
            "far drop 42",
            "end true"
        ]
    );
    assert!(!drag_active());
    assert!(!first.manager.drag_elsewhere());
}

#[test]
fn outside_every_window_nothing_takes_the_drop_and_a_cancel_clears_the_other_window() {
    let log = Log::default();
    let (mut first, mut second) = windows(&log);
    start(&mut first);
    take(&log);
    let (source, other) = (first.id, second.id);
    let near = first.center(NEAR);

    // Over no window of the app: every target lets go.
    route(
        &mut [first.borrow(), second.borrow()],
        Some(source),
        DragPlace::Outside,
        DragStep::Release,
    );
    // The source's window learns the release is over no window.
    assert!(first.manager.drag_outside());
    first
        .manager
        .on_pointer_up(near, 0, &first.hits, &mut first.root, &first.boxes);
    assert_eq!(take(&log), ["near hover false", "end false"]);
    assert!(!drag_active());

    // Cancelled while over the second window: its target lets go before the
    // source's window cancels.
    start(&mut first);
    let far = second.center(FAR);
    route(
        &mut [first.borrow(), second.borrow()],
        Some(source),
        DragPlace::Window(other, far),
        DragStep::Move,
    );
    take(&log);
    let repaint = route(
        &mut [first.borrow(), second.borrow()],
        Some(source),
        DragPlace::Outside,
        DragStep::Cancel,
    );
    assert_eq!(repaint, [other]);
    first
        .manager
        .cancel_interaction(&mut first.root, &first.boxes);
    assert_eq!(take(&log), ["far hover false", "end false"]);
    assert!(!drag_active());
}

#[test]
fn a_session_the_host_drives_is_routed_with_no_source_window() {
    let log = Log::default();
    let (mut first, mut second) = windows(&log);
    let (one, two) = (first.id, second.id);
    let (near, far) = (first.center(NEAR), second.center(FAR));
    assert!(iron_engine_core::core::drag_drop::start_host_drag(
        near,
        iron_engine_core::core::drag_drop::DragStart::new(DragData::new(7_u32))
    ));
    route(
        &mut [first.borrow(), second.borrow()],
        None,
        DragPlace::Window(one, near),
        DragStep::Move,
    );
    let repaint = route(
        &mut [first.borrow(), second.borrow()],
        None,
        DragPlace::Window(two, far),
        DragStep::Move,
    );
    assert_eq!(repaint, [one, two]);
    assert!(!first.manager.drag_elsewhere(), "no window routes it");
    route(
        &mut [first.borrow(), second.borrow()],
        None,
        DragPlace::Window(two, far),
        DragStep::Release,
    );
    assert!(iron_engine_core::core::drag_drop::end_host_drag());
    assert_eq!(
        take(&log),
        [
            "near hover true",
            "near hover false",
            "far hover true",
            "far hover false",
            "far drop 7"
        ]
    );
    assert!(!drag_active());
}
