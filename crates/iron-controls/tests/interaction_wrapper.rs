//! `Md3Interaction`: the interaction events of a whole subtree, and content
//! built from the interaction state.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::interaction::Md3Interaction;
use iron_controls::text::Md3Text;
use iron_controls::widget_kit::interaction_events::{InteractionSignals, InteractionSnapshot};
use iron_engine_core::core::conductor::VirtualClock;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{find_widget, tick_child, FlexContainer, Widget, WidgetId};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::render;

mod support {
    pub mod interaction_contract;
}
use support::interaction_contract::{keeps_the_repeat_contract, Bench, Probe};

/// A tree laid out in a frame, with the box of every widget.
struct Tree {
    root: Box<dyn Widget>,
    boxes: LayoutBoxes,
}

impl Tree {
    fn new(root: impl Widget + 'static) -> Self {
        let mut root: Box<dyn Widget> = Box::new(root);
        let boxes = render(&mut root, &ThemeManager::default()).boxes;
        Self { root, boxes }
    }
    fn rect(&self, id: WidgetId) -> LayoutRect {
        *self.boxes.get(&id).expect("the widget has a box")
    }
    fn center(&self, id: WidgetId) -> (f32, f32) {
        let r = self.rect(id);
        (r.x + r.width * 0.5, r.y + r.height * 0.5)
    }
    fn send(&mut self, id: WidgetId, event: DomEvent) {
        let rect = self.rect(id);
        self.root.dispatch_event_to_target(id, &event, rect);
    }
    fn kind(&mut self, id: WidgetId, kind: DomEventKind) {
        self.send(id, DomEvent::new(kind));
    }
    /// The pointer comes over `id`, as the host tells it.
    fn enter(&mut self, id: WidgetId) {
        let (x, y) = self.center(id);
        self.kind(id, DomEventKind::PointerEnter);
        self.send(id, DomEvent::pointer_move(x, y));
    }
    fn down(&mut self, id: WidgetId) {
        let (x, y) = self.center(id);
        self.send(id, DomEvent::pointer_down(x, y, 0));
    }
    fn up(&mut self, id: WidgetId) {
        let (x, y) = self.center(id);
        self.send(id, DomEvent::pointer_up(x, y, 0));
    }
    fn click(&mut self, id: WidgetId) {
        let (x, y) = self.center(id);
        self.send(id, DomEvent::click(x, y));
    }
    fn step(&mut self) -> bool {
        tick_child(self.root.as_mut(), 0.016)
    }
    fn settle(&mut self) {
        for _ in 0..600 {
            if !self.step() {
                break;
            }
        }
    }
}

const A: WidgetId = WidgetId(9_000_001);
const B: WidgetId = WidgetId(9_000_002);
const OUTSIDE: WidgetId = WidgetId(9_000_003);
const WRAPPER: WidgetId = WidgetId(9_000_004);

fn button(id: WidgetId) -> Md3Button {
    Md3Button::new("Go", ButtonVariant::Filled).with_id(id)
}

/// A wrapper around two buttons, next to a button outside it.
fn page(probe: &Probe, clicks: &Rc<Cell<u32>>) -> Tree {
    let count = clicks.clone();
    let wrapper = observed!(
        Md3Interaction::new(
            FlexContainer::row()
                .with_child(button(A).with_on_click(move || count.set(count.get() + 1)))
                .with_child(button(B)),
        )
        .with_id(WRAPPER)
        .with_on_click(probe.activation()),
        probe
    );
    Tree::new(
        FlexContainer::col()
            .with_child(wrapper)
            .with_child(button(OUTSIDE)),
    )
}

#[test]
fn the_wrapper_sees_the_hover_of_its_whole_subtree() {
    let probe = Probe::new();
    let mut tree = page(&probe, &Rc::default());
    tree.settle();
    tree.enter(A);
    assert_eq!(probe.hover(), [true]);
    // From one widget inside to another: no change, now or after the frame.
    tree.kind(A, DomEventKind::PointerLeave);
    tree.enter(B);
    tree.settle();
    assert_eq!(probe.hover(), [true]);
    assert!(probe.state().hovered);
    // Out of the wrapper: reported by the next frame.
    tree.kind(B, DomEventKind::PointerLeave);
    tree.enter(OUTSIDE);
    tree.settle();
    assert_eq!(probe.hover(), [true, false]);
    assert!(!probe.state().hovered);
    // What happens outside is not the wrapper's.
    tree.down(OUTSIDE);
    tree.up(OUTSIDE);
    tree.click(OUTSIDE);
    tree.settle();
    assert_eq!(probe.hover(), [true, false]);
    assert!(probe.press().is_empty());
    assert_eq!(probe.activations.get(), 0);
}

#[test]
fn the_wrapper_sees_the_focus_move_inside_it_as_one_focus() {
    let probe = Probe::new();
    let mut tree = page(&probe, &Rc::default());
    tree.kind(A, DomEventKind::Focus);
    tree.kind(A, DomEventKind::Blur);
    tree.kind(B, DomEventKind::Focus);
    tree.settle();
    assert_eq!(probe.focus(), [true]);
    tree.kind(B, DomEventKind::Blur);
    tree.kind(OUTSIDE, DomEventKind::Focus);
    tree.settle();
    assert_eq!(probe.focus(), [true, false]);
}

#[test]
fn the_wrapper_reports_press_click_and_double_click_and_keeps_the_content_working() {
    let probe = Probe::new();
    let clicks = Rc::new(Cell::new(0));
    let mut tree = page(&probe, &clicks);
    tree.down(A);
    assert_eq!(probe.press(), [true]);
    tree.up(A);
    tree.click(A);
    assert_eq!(probe.press(), [true, false]);
    assert_eq!(clicks.get(), 1, "the button inside still clicks");
    assert_eq!(probe.activations.get(), 1, "and the wrapper hears it");
    let (x, y) = tree.center(A);
    tree.send(A, DomEvent::double_click(x, y));
    assert_eq!(probe.double_clicks.get(), 1);
}

#[test]
fn a_long_press_on_the_wrapper_keeps_the_click_from_the_content() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let probe = Probe::new();
    let clicks = Rc::new(Cell::new(0));
    let mut tree = page(&probe, &clicks);
    tree.settle();
    tree.down(A);
    assert!(!tree.root.tick_idle());
    clock.advance(Duration::from_millis(499));
    tree.step();
    assert_eq!(probe.long_presses.get(), 0);
    clock.advance(Duration::from_millis(1));
    tree.step();
    assert_eq!(probe.long_presses.get(), 1);
    tree.up(A);
    tree.click(A);
    assert_eq!(
        clicks.get(),
        0,
        "the release of a long press is not a click"
    );
    assert_eq!(probe.activations.get(), 0);
    // A press that moves away is not a long press.
    tree.down(A);
    let (x, y) = tree.center(A);
    tree.send(A, DomEvent::pointer_move(x + 20.0, y));
    clock.advance(Duration::from_millis(900));
    tree.settle();
    assert_eq!(probe.long_presses.get(), 1);
    tree.up(A);
    tree.kind(A, DomEventKind::PointerLeave);
    tree.settle();
    assert!(tree.root.tick_idle(), "nothing waits at rest");
}

#[test]
fn the_wrapper_is_focusable_only_when_asked() {
    let plain = Md3Interaction::new(Md3Text::new("x"));
    assert!(!plain.is_focusable());
    let probe = Probe::new();
    let asked = Md3Interaction::new(Md3Text::new("x"))
        .with_focusable(true)
        .with_on_click(probe.activation());
    assert!(asked.is_focusable());
    assert!(!Md3Interaction::new(Md3Text::new("x"))
        .with_focusable(true)
        .with_disabled(true)
        .is_focusable());
    let mut bench = Bench::new(Box::new(asked));
    bench.kind(DomEventKind::Focus);
    bench.key(vk::Enter, false);
    bench.key(vk::Enter, true);
    assert_eq!(probe.activations.get(), 1, "a held key clicks once");
}

#[test]
fn the_wrapper_repeats_its_click_while_held() {
    keeps_the_repeat_contract("wrapper", &|p| {
        Box::new(
            Md3Interaction::new(Md3Text::new("+"))
                .with_focusable(true)
                .with_on_click(p.activation())
                .with_repeat(true),
        )
    });
}

#[test]
fn a_disabled_wrapper_reports_nothing() {
    let probe = Probe::new();
    let mut bench = Bench::new(Box::new(
        observed!(Md3Interaction::new(Md3Text::new("x")), &probe)
            .with_on_click(probe.activation())
            .with_disabled(true),
    ));
    bench.hover();
    bench.tap();
    bench.settle();
    assert!(probe.hover().is_empty() && probe.press().is_empty());
    assert_eq!(probe.activations.get(), 0);
}

#[test]
fn built_content_follows_the_interaction_state() {
    const LABEL: WidgetId = WidgetId(9_000_010);
    let made = Rc::new(Cell::new(None::<InteractionSignals>));
    let (out, builds) = (made.clone(), Rc::new(Cell::new(0)));
    let built = builds.clone();
    let wrapper = Md3Interaction::build(move |state| {
        out.set(Some(state));
        built.set(built.get() + 1);
        Md3Text::new(Prop::derived(move || {
            if state.pressed.get() {
                "pressed"
            } else if state.hovered.get() {
                "hovered"
            } else if state.focused.get() {
                "focused"
            } else {
                "rest"
            }
            .to_owned()
        }))
        .with_id(LABEL)
    });
    let signals = made.get().expect("the builder ran");
    assert_eq!(wrapper.interaction_signals(), Some(signals));
    let mut bench = Bench::new(Box::new(wrapper));
    let text = |bench: &Bench| {
        find_widget(bench.root.as_ref(), LABEL)
            .and_then(|w| w.as_any().downcast_ref::<Md3Text>())
            .expect("the label is mounted")
            .text()
    };
    bench.settle();
    assert_eq!(text(&bench), "rest");
    bench.hover();
    bench.settle();
    assert_eq!(text(&bench), "hovered");
    bench.down();
    bench.settle();
    assert_eq!(text(&bench), "pressed");
    bench.up();
    bench.leave();
    bench.settle();
    assert_eq!(text(&bench), "rest");
    assert_eq!(signals.snapshot(), InteractionSnapshot::default());
    assert_eq!(builds.get(), 1, "the builder runs once");
    assert!(bench.idle());
    // The signals belong to the wrapper.
    assert!(signals.hovered.is_alive());
    drop(bench);
    assert!(!signals.hovered.is_alive() && !signals.pressed.is_alive());
    assert!(!signals.focused.is_alive());
}
