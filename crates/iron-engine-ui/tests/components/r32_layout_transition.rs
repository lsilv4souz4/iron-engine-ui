//! Animating between layouts: a keyed list reorders, items enter and
//! leave, and an element flies between two screens only when the app asks for it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const W: u32 = 400;
const H: u32 = 600;
const ROW: f32 = 40.0;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let app = WinitApp::new("layout", W, H).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
        };
        host.frame();
        host.settle();
        host
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(W, H), "layout rejected");
    }
    fn step(&mut self, ms: u64) -> bool {
        self.now += Duration::from_millis(ms);
        let active = self.app.step_frame_with_now(self.now).1;
        self.frame();
        active
    }
    fn settle(&mut self) {
        for _ in 0..400 {
            if !self.step(16) {
                break;
            }
        }
        self.frame();
    }
    fn list(&self) -> &[Box<dyn Widget>] {
        self.app.root_widget().expect("root").children()[0].children()
    }
    fn item(&self, index: usize) -> &Md3Animated {
        self.list()[index].as_any().downcast_ref().expect("wrapped")
    }
}

fn row() -> Box<dyn Widget> {
    Box::new(FlexContainer::new(
        FlexDivStyle::col().with_height(CssValue::Dp(ROW)),
    ))
}

fn linear() -> LayoutTransition {
    LayoutTransition::new()
        .with_duration(0.2)
        .with_ease(Ease::linear())
}

fn list_of(items: Signal<Vec<u32>>, transition: &LayoutTransition) -> FlexContainer {
    let list =
        KeyedList::new(items, |item: &u32| *item, |_| row()).with_layout_transition(transition);
    FlexContainer::col().with_child(list)
}

/// Where the top-left corner of the item is painted now.
fn painted_y(item: &Md3Animated) -> f32 {
    let rect = item.props().measured();
    item.paint_transform(rect).point(rect.x, rect.y)[1]
}

#[test]
fn reordering_a_keyed_list_animates_each_item_from_its_old_place_to_the_new() {
    let items = Signal::new(vec![1, 2, 3]);
    let mut host = Host::new(list_of(items, &linear()));
    let id_of_first = host.item(0).id();
    assert_eq!(host.item(0).props().measured().y, 0.0);

    items.set(vec![3, 2, 1]);
    host.step(16);

    // Item 1 moved from the top to the bottom, and still shows at the top.
    let moved = host.item(2);
    assert_eq!(moved.id(), id_of_first, "the widget survived the move");
    assert_eq!(moved.props().measured().y, 2.0 * ROW);
    assert!(
        painted_y(moved) < 1.0,
        "starts at its old place: {}",
        painted_y(moved)
    );
    assert!(
        painted_y(host.item(0)) > 2.0 * ROW - 1.0,
        "item 3 starts at the bottom"
    );
    assert_eq!(painted_y(host.item(1)), ROW, "item 2 never moved");

    host.step(16);
    let y = painted_y(host.item(2));
    assert!(y > 0.0 && y < 2.0 * ROW, "travelling: {y}");

    host.settle();
    assert_eq!(painted_y(host.item(2)), 2.0 * ROW, "arrived");
    assert!(!host.step(16), "and stopped asking for frames");
}

#[test]
fn a_reorder_during_a_reorder_starts_from_where_the_item_is_on_screen() {
    let items = Signal::new(vec![1, 2]);
    let mut host = Host::new(list_of(items, &linear()));
    items.set(vec![2, 1]);
    host.step(16);
    for _ in 0..4 {
        host.step(16);
    }
    let middle = painted_y(host.item(1));
    assert!(middle > 0.0 && middle < ROW, "{middle}");

    items.set(vec![1, 2]);
    host.step(16);
    let again = painted_y(host.item(0));
    assert!((again - middle).abs() < 8.0, "no jump: {middle} -> {again}");
}

#[test]
fn a_new_item_enters_and_a_removed_one_stays_alive_while_it_leaves() {
    let items = Signal::new(vec![1, 2]);
    let mut host = Host::new(list_of(items, &linear()));
    let height = |host: &Host| {
        host.app.root_widget().unwrap().children()[0]
            .children()
            .len()
    };

    items.set(vec![1, 2, 3]);
    host.step(16);
    assert!(
        host.item(2).paint_opacity() < 0.5,
        "enters from transparent"
    );
    host.settle();
    assert_eq!(host.item(2).paint_opacity(), 1.0);

    items.set(vec![2, 3]);
    host.step(16);
    assert_eq!(height(&host), 3, "the old content is still mounted");
    let leaving = host.item(2);
    assert_eq!(leaving.props().measured().y, 0.0, "in the place it had");
    assert!(leaving.is_exiting());
    let first = host.item(0).props().measured();
    assert_eq!(first.y, 0.0, "the others closed the gap");
    let y = painted_y(host.item(0));
    assert!(y > 0.0, "and travel there: {y}");

    host.settle();
    assert_eq!(height(&host), 2, "gone at the end");
    assert!(!host.step(16));
}

#[test]
fn an_item_that_comes_back_while_leaving_is_the_same_widget() {
    let items = Signal::new(vec![1, 2]);
    let transition = linear();
    let list = KeyedList::new(items, |i: &u32| *i, |_| row()).with_layout_transition(&transition);
    let mut host = Host::new(FlexContainer::col().with_child(list));
    let builds = |host: &Host| {
        host.app.root_widget().unwrap().children()[0]
            .as_any()
            .downcast_ref::<KeyedList<u32, u32>>()
            .unwrap()
            .builds()
    };
    assert_eq!(builds(&host), 2);
    items.set(vec![1]);
    host.step(16);
    host.step(16);
    items.set(vec![1, 2]);
    host.step(16);
    assert_eq!(builds(&host), 2, "not rebuilt");
    assert!(!host.item(1).is_exiting());
    host.settle();
    assert_eq!(host.list().len(), 2);
    assert_eq!(host.item(1).paint_opacity(), 1.0);
}

#[test]
fn reduced_motion_moves_nothing_and_fades_by_default() {
    let items = Signal::new(vec![1, 2]);
    let mut host = Host::new(list_of(items, &linear()));
    host.app.theme_manager_mut().set_reduced_motion(true);
    host.step(16);
    items.set(vec![2, 1]);
    host.step(16);
    assert_eq!(painted_y(host.item(1)), ROW, "no travel");
    assert!(host.item(1).paint_opacity() < 1.0, "a short fade");
    host.settle();
    assert_eq!(host.item(1).paint_opacity(), 1.0);
}

#[test]
fn reduced_motion_can_jump() {
    let items = Signal::new(vec![1, 2]);
    let transition = linear().with_reduced_motion_policy(ReducedMotion::JumpToEnd);
    let mut host = Host::new(list_of(items, &transition));
    host.app.theme_manager_mut().set_reduced_motion(true);
    host.step(16);
    items.set(vec![2]);
    host.step(16);
    assert_eq!(host.item(0).paint_opacity(), 1.0);
    assert_eq!(painted_y(host.item(0)), 0.0);
    host.settle();
    assert_eq!(host.list().len(), 1, "the removed item leaves at once");
}

#[test]
fn any_animated_widget_can_use_a_transition_when_the_app_captures_first() {
    let transition = linear();
    let props = MotionProps::new();
    let spacer = MotionProps::new();
    spacer.height.set(40.0);
    let height = spacer.height.clone();
    let animated = Md3Animated::new(props.clone(), FlexContainer::col())
        .with_layout_transition(&transition)
        .with_layout_style(FlexDivStyle::col().with_height(CssValue::Dp(10.0)));
    let top = Md3Animated::new(spacer, FlexContainer::col());
    let mut host = Host::new(FlexContainer::col().with_child(top).with_child(animated));
    let at = |host: &Host| {
        let item: &Md3Animated = host.app.root_widget().unwrap().children()[1]
            .as_any()
            .downcast_ref()
            .unwrap();
        (item.props().measured().y, painted_y(item))
    };
    assert_eq!(at(&host).0, 40.0);

    // Without capture a layout change just happens.
    height.set(60.0);
    host.step(16);
    assert_eq!(at(&host), (60.0, 60.0));

    transition.capture();
    height.set(100.0);
    host.step(16);
    let (laid, painted) = at(&host);
    assert_eq!(laid, 100.0);
    assert!(painted < 61.0, "from where it was: {painted}");
}

fn hero_page(shared: Option<&SharedElement>, top: f32) -> Vec<Box<dyn Widget>> {
    let mut hero = Md3Animated::new(MotionProps::new(), FlexContainer::col()).with_layout_style(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(80.0))
            .with_height(CssValue::Dp(ROW)),
    );
    if let Some(shared) = shared {
        hero = hero.with_shared_element(shared);
    }
    let spacer = FlexContainer::new(FlexDivStyle::col().with_height(CssValue::Dp(top)));
    vec![Box::new(spacer), Box::new(hero)]
}

fn two_screens(screen: Signal<u32>, shared: Option<SharedElement>) -> FlexContainer {
    FlexContainer::col().with_child(DynamicView::new(
        move || screen.get(),
        move |page: &u32| hero_page(shared.as_ref(), if *page == 0 { 10.0 } else { 200.0 }),
    ))
}

fn hero_y(host: &Host) -> (f32, f32) {
    let hero: &Md3Animated = host.list()[1].as_any().downcast_ref().unwrap();
    (hero.props().measured().y, painted_y(hero))
}

#[test]
fn a_shared_element_flies_from_the_previous_screen() {
    let screen = Signal::new(0);
    let shared = SharedElement::new()
        .with_duration(0.2)
        .with_ease(Ease::linear());
    let mut host = Host::new(two_screens(screen, Some(shared)));
    assert_eq!(hero_y(&host), (10.0, 10.0));

    screen.set(1);
    host.step(16);
    let (laid, painted) = hero_y(&host);
    assert_eq!(laid, 200.0);
    assert!(
        painted < 11.0,
        "starts where the old screen had it: {painted}"
    );
    host.settle();
    assert_eq!(hero_y(&host), (200.0, 200.0));
    assert!(!host.step(16));
}

#[test]
fn navigation_stays_without_a_flight_unless_the_app_asks() {
    let screen = Signal::new(0);
    let mut host = Host::new(two_screens(screen, None));
    screen.set(1);
    host.step(16);
    assert_eq!(
        hero_y(&host),
        (200.0, 200.0),
        "no shared element, no flight"
    );
}

#[test]
fn a_stale_shared_element_does_not_fly() {
    let screen = Signal::new(0);
    // Nothing is fresh with an empty window.
    let shared = SharedElement::new().with_window(0.0);
    let mut host = Host::new(two_screens(screen, Some(shared)));
    screen.set(1);
    host.step(16);
    assert_eq!(hero_y(&host), (200.0, 200.0));
}

#[test]
fn a_group_hands_out_one_shared_element_per_key() {
    let group = SharedElementGroup::new();
    assert_eq!(group.element("foto-1"), group.element("foto-1"));
    assert_ne!(group.element("foto-1"), group.element("foto-2"));
}

/// Lays `root` out in a 400x300 window and returns the box of the first item.
fn first_item_box(root: impl Widget + 'static) -> LayoutRect {
    let mut app = WinitApp::new("item-style", 400, 300).with_root(root);
    for _ in 0..3 {
        assert!(app.build_main_scene(400, 300), "layout rejected");
    }
    let item: &Md3Animated = app.root_widget().expect("root").children()[0].children()[0]
        .as_any()
        .downcast_ref()
        .expect("wrapped");
    item.props().measured()
}

fn fill_style() -> FlexDivStyle {
    FlexDivStyle::col()
        .with_position(LayoutPosition::Absolute)
        .with_inset(
            CssValue::Dp(0.0),
            CssValue::Dp(0.0),
            CssValue::Dp(0.0),
            CssValue::Dp(0.0),
        )
}

#[test]
fn an_item_style_of_absolute_inset_zero_fills_the_window_in_either_call_order() {
    let build = || {
        KeyedList::new(
            vec![1u32],
            |i: &u32| *i,
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        )
        .with_layout_style(FlexDivStyle::col().with_height(CssValue::Percent(100.0)))
    };
    let transition = linear();
    let a = build()
        .with_item_style(fill_style())
        .with_layout_transition(&transition);
    let b = build()
        .with_layout_transition(&transition)
        .with_item_style(fill_style());
    let mut c = build().with_layout_transition(&transition);
    c.set_item_style(fill_style());
    for (n, list) in [a, b, c].into_iter().enumerate() {
        let root = FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(300.0))
                .with_position(LayoutPosition::Relative),
        )
        .with_child(list);
        let rect = first_item_box(root);
        assert_eq!((rect.width, rect.height), (400.0, 300.0), "case {n}");
    }
}

#[test]
fn an_item_style_with_half_height_measures_half_of_the_list() {
    let transition = linear();
    for item_first in [true, false] {
        let half = FlexDivStyle::col().with_height(CssValue::Percent(50.0));
        let list = KeyedList::new(
            vec![1u32],
            |i: &u32| *i,
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        )
        .with_layout_style(FlexDivStyle::col().with_height(CssValue::Percent(100.0)));
        let list = if item_first {
            list.with_item_style(half)
                .with_layout_transition(&transition)
        } else {
            list.with_layout_transition(&transition)
                .with_item_style(half)
        };
        let root = FlexContainer::new(FlexDivStyle::col().with_height(CssValue::Percent(100.0)))
            .with_child(list);
        let rect = first_item_box(root);
        assert_eq!(rect.height, 150.0, "item_first={item_first}");
    }
}
