//! Shared by the interaction-event tests of every component crate (included
//! with `#[path]`): the probe the builders write to and the contract every
//! component that reports interaction events keeps.

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use iron_controls::widget_kit::interaction_events::{InteractionSignals, InteractionSnapshot};
use iron_engine_core::core::conductor::VirtualClock;
use iron_engine_core::core::graph::Owner;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, Widget};
use iron_engine_core::js::events::{set_key_repeat, DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::render;

/// What the interaction builders of a component reported.
#[derive(Clone)]
pub struct Probe {
    pub hover: Rc<RefCell<Vec<bool>>>,
    pub focus: Rc<RefCell<Vec<bool>>>,
    pub press: Rc<RefCell<Vec<bool>>>,
    pub long_presses: Rc<Cell<u32>>,
    pub double_clicks: Rc<Cell<u32>>,
    /// Activations of the component itself (its click or change callback).
    pub activations: Rc<Cell<u32>>,
    pub signals: InteractionSignals,
    _owner: Rc<Owner>,
}

impl Probe {
    pub fn new() -> Self {
        let owner = Owner::new();
        Self {
            hover: Rc::default(),
            focus: Rc::default(),
            press: Rc::default(),
            long_presses: Rc::default(),
            double_clicks: Rc::default(),
            activations: Rc::default(),
            signals: InteractionSignals::new_in(&owner),
            _owner: Rc::new(owner),
        }
    }
    pub fn hover(&self) -> Vec<bool> {
        self.hover.borrow().clone()
    }
    pub fn focus(&self) -> Vec<bool> {
        self.focus.borrow().clone()
    }
    pub fn press(&self) -> Vec<bool> {
        self.press.borrow().clone()
    }
    /// A callback that counts one activation.
    pub fn activation(&self) -> impl Fn() + 'static {
        let count = self.activations.clone();
        move || count.set(count.get() + 1)
    }
    pub fn state(&self) -> InteractionSnapshot {
        self.signals.snapshot()
    }
}

/// Builds a component that reports to the probe.
pub type Make = Box<dyn Fn(&Probe) -> Box<dyn Widget>>;
/// Builds a component with no interaction callback.
pub type MakePlain = Box<dyn Fn() -> Box<dyn Widget>>;

/// `$widget` with every interaction builder writing to `$probe`.
#[macro_export]
macro_rules! observed {
    ($widget:expr, $probe:expr) => {{
        let probe = $probe;
        let (long, double) = (probe.long_presses.clone(), probe.double_clicks.clone());
        let press = probe.press.clone();
        $crate::observed_hover_focus!($widget, probe)
            .with_on_press_change(move |on| press.borrow_mut().push(on))
            .with_on_long_press(move || long.set(long.get() + 1))
            .with_on_double_click(move || double.set(double.get() + 1))
    }};
}

/// `$widget` with the hover, focus and signal builders writing to `$probe`.
#[macro_export]
macro_rules! observed_hover_focus {
    ($widget:expr, $probe:expr) => {{
        let probe = $probe;
        let (hover, focus) = (probe.hover.clone(), probe.focus.clone());
        $widget
            .with_on_hover(move |on| hover.borrow_mut().push(on))
            .with_on_focus_change(move |on| focus.borrow_mut().push(on))
            .with_interaction_signals(&probe.signals)
    }};
}

/// A widget laid out in a frame, driven the way the tree drives it.
pub struct Bench {
    pub root: Box<dyn Widget>,
    pub rect: LayoutRect,
    /// Where the pointer presses, inside the box.
    pub at: (f32, f32),
}

impl Bench {
    pub fn new(mut root: Box<dyn Widget>) -> Self {
        let theme = ThemeManager::default();
        let id = root.id();
        let rendered = render(&mut root, &theme);
        let rect = *rendered.boxes.get(&id).expect("the widget has a box");
        let at = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        Self { root, rect, at }
    }
    pub fn send(&mut self, event: DomEvent) {
        let id = self.root.id();
        self.root.dispatch_event_to_target(id, &event, self.rect);
    }
    pub fn kind(&mut self, kind: DomEventKind) {
        self.send(DomEvent::new(kind));
    }
    pub fn hover(&mut self) {
        self.send(DomEvent::pointer_move(self.at.0, self.at.1));
    }
    pub fn leave(&mut self) {
        self.send(DomEvent::pointer_move(
            self.rect.x - 50.0,
            self.rect.y - 50.0,
        ));
        self.kind(DomEventKind::PointerLeave);
    }
    pub fn down(&mut self) {
        self.send(DomEvent::pointer_down(self.at.0, self.at.1, 0));
    }
    pub fn up(&mut self) {
        self.send(DomEvent::pointer_up(self.at.0, self.at.1, 0));
    }
    pub fn click(&mut self) {
        self.send(DomEvent::click(self.at.0, self.at.1));
    }
    /// A whole tap: press, release and the click the host sends after it.
    pub fn tap(&mut self) {
        self.down();
        self.up();
        self.click();
    }
    pub fn key(&mut self, key_code: u32, repeat: bool) {
        set_key_repeat(repeat);
        self.kind(DomEventKind::KeyDown {
            key_code,
            shift: false,
            ctrl: false,
            alt: false,
        });
        set_key_repeat(false);
    }
    /// One frame of the scheduler; whether the widget asks for another.
    pub fn step(&mut self) -> bool {
        tick_child(self.root.as_mut(), 0.016)
    }
    /// Frames until the animations rest (the virtual clock does not move).
    pub fn settle(&mut self) {
        for _ in 0..600 {
            if !self.step() {
                break;
            }
        }
    }
    pub fn idle(&self) -> bool {
        self.root.tick_idle()
    }
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// What a component with interaction events keeps, whatever it is.
///
/// `make` builds the component with [`observed!`] over `probe`.
/// `activates_on_click` says whether a click on the middle of the component
/// counts in `probe.activations` (a button, a switch); the contract then
/// also checks that the release of a long press is not a click.
pub fn keeps_the_interaction_contract(
    name: &str,
    make: &dyn Fn(&Probe) -> Box<dyn Widget>,
    activates_on_click: bool,
) {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let probe = Probe::new();
    let mut bench = Bench::new(make(&probe));
    bench.settle();
    assert!(probe.hover().is_empty(), "{name}: hover at rest");
    assert!(probe.focus().is_empty(), "{name}: focus at rest");
    assert!(probe.press().is_empty(), "{name}: press at rest");

    // Hover: once per change, with the right value.
    bench.hover();
    bench.hover();
    assert_eq!(probe.hover(), [true], "{name}: hover in");
    assert!(probe.state().hovered, "{name}: hovered signal");
    bench.leave();
    assert_eq!(probe.hover(), [true, false], "{name}: hover out");
    assert!(!probe.state().hovered, "{name}: hovered signal out");
    bench.hover();
    assert_eq!(probe.hover(), [true, false, true], "{name}: hover again");

    // Focus.
    bench.kind(DomEventKind::Focus);
    bench.kind(DomEventKind::Focus);
    assert_eq!(probe.focus(), [true], "{name}: focus in");
    assert!(probe.state().focused, "{name}: focused signal");

    // Press, held still: the long press fires once, after the delay.
    bench.down();
    assert_eq!(probe.press(), [true], "{name}: press in");
    assert!(probe.state().pressed, "{name}: pressed signal");
    assert!(!bench.idle(), "{name}: the hold waits for its tick");
    bench.settle();
    assert!(!bench.idle(), "{name}: still waiting after the animations");
    clock.advance(ms(300));
    bench.step();
    assert_eq!(probe.long_presses.get(), 0, "{name}: long press too early");
    clock.advance(ms(300));
    bench.step();
    assert_eq!(probe.long_presses.get(), 1, "{name}: long press");
    clock.advance(ms(2000));
    bench.settle();
    assert_eq!(probe.long_presses.get(), 1, "{name}: long press once");
    let before = probe.activations.get();
    bench.up();
    bench.click();
    assert_eq!(probe.press(), [true, false], "{name}: press out");
    assert!(!probe.state().pressed, "{name}: pressed signal out");
    assert_eq!(
        probe.activations.get(),
        before,
        "{name}: the release of a long press is not a click"
    );
    if activates_on_click {
        bench.tap();
        assert_eq!(
            probe.activations.get(),
            before + 1,
            "{name}: the next tap clicks"
        );
    } else {
        bench.tap();
    }
    assert_eq!(
        probe.long_presses.get(),
        1,
        "{name}: a tap is no long press"
    );
    assert_eq!(
        probe.press(),
        [true, false, true, false],
        "{name}: a tap is one press"
    );

    // Moving away gives the long press up.
    bench.down();
    bench.send(DomEvent::pointer_move(bench.at.0 + 12.0, bench.at.1));
    clock.advance(ms(800));
    bench.settle();
    assert_eq!(probe.long_presses.get(), 1, "{name}: moved away");
    bench.up();
    bench.settle();

    // So does a cancel.
    bench.down();
    bench.kind(DomEventKind::PointerCancel);
    clock.advance(ms(800));
    bench.settle();
    assert_eq!(probe.long_presses.get(), 1, "{name}: cancelled");
    assert_eq!(
        probe.press().last(),
        Some(&false),
        "{name}: a cancel ends the press"
    );

    // And losing the focus.
    bench.hover();
    bench.down();
    bench.kind(DomEventKind::Blur);
    clock.advance(ms(800));
    bench.settle();
    assert_eq!(probe.long_presses.get(), 1, "{name}: blurred");
    assert_eq!(probe.focus(), [true, false], "{name}: focus out");
    assert!(!probe.state().focused, "{name}: focused signal out");
    assert_eq!(
        probe.press().last(),
        Some(&false),
        "{name}: a blur ends the press"
    );
    bench.up();

    // Double click.
    bench.send(DomEvent::double_click(bench.at.0, bench.at.1));
    assert_eq!(probe.double_clicks.get(), 1, "{name}: double click");

    // At rest again: nothing waits.
    bench.leave();
    bench.settle();
    assert!(bench.idle(), "{name}: idle at rest");
    assert_eq!(
        probe.state(),
        InteractionSnapshot::default(),
        "{name}: signals at rest"
    );
}

/// A component without interaction callbacks keeps no hold: pressed and
/// with its animations at rest it is idle, and asks for no frame while the
/// clock runs.
pub fn stays_idle_without_callbacks(name: &str, make: &dyn Fn() -> Box<dyn Widget>) {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let mut bench = Bench::new(make());
    bench.settle();
    bench.hover();
    bench.down();
    bench.settle();
    assert!(bench.idle(), "{name}: pressed, no callback, idle");
    clock.advance(ms(5000));
    assert!(bench.idle(), "{name}: still idle after the delays");
    assert!(!bench.step(), "{name}: asks for no frame");
    bench.up();
    bench.leave();
    bench.settle();
    assert!(bench.idle(), "{name}: idle at rest");
}

/// Press-and-hold repeat: `make` builds the component with `with_repeat(true)`
/// and its click counted in `probe.activations`.
pub fn keeps_the_repeat_contract(name: &str, make: &dyn Fn(&Probe) -> Box<dyn Widget>) {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let probe = Probe::new();
    let count = || probe.activations.get();
    let mut bench = Bench::new(make(&probe));
    bench.settle();

    bench.tap();
    assert_eq!(count(), 1, "{name}: a tap clicks once");

    bench.down();
    assert!(!bench.idle(), "{name}: the repeat waits for its tick");
    clock.advance(ms(399));
    bench.step();
    assert_eq!(count(), 1, "{name}: before the delay");
    clock.advance(ms(1));
    bench.step();
    assert_eq!(count(), 2, "{name}: first repeat at the delay");
    bench.step();
    assert_eq!(count(), 2, "{name}: one repeat per interval");
    clock.advance(ms(59));
    bench.step();
    assert_eq!(count(), 2, "{name}: before the interval");
    clock.advance(ms(1));
    bench.step();
    assert_eq!(count(), 3, "{name}: second repeat");
    clock.advance(ms(60));
    bench.step();
    assert_eq!(count(), 4, "{name}: third repeat");
    // A stall is not paid back with a burst.
    clock.advance(ms(1000));
    bench.step();
    bench.step();
    assert_eq!(count(), 5, "{name}: one repeat after a stall");
    // The release that ends the hold is not one more click.
    bench.up();
    bench.click();
    assert_eq!(count(), 5, "{name}: no click at the release");
    clock.advance(ms(1000));
    bench.settle();
    assert_eq!(count(), 5, "{name}: the repeat ended");
    assert!(bench.idle(), "{name}: idle after the hold");

    // The keyboard: the system's repeat of a held key activates again.
    bench.key(vk::Enter, false);
    assert_eq!(count(), 6, "{name}: Enter");
    bench.key(vk::Enter, true);
    bench.key(vk::Enter, true);
    assert_eq!(count(), 8, "{name}: held Enter repeats");
}
