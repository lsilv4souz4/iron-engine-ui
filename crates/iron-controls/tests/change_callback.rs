//! `with_on_change` of the selection controls (switch, checkbox, filter
//! chip): called once per user toggle (pointer, keyboard, accessibility
//! action), after the state and a bound signal are written; never on a
//! programmatic change nor on a change of a bound signal.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::RefCell;
use std::rc::Rc;

use iron_controls::selection::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::interaction::InteractionManager;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::semantic_dispatch::dispatch_semantic_action;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, Widget, WidgetId};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::testing::{render, Rendered};

/// A control in a window.
struct Page {
    root: Box<dyn Widget>,
    id: WidgetId,
    frame: Rendered,
}

impl Page {
    fn new(widget: impl Widget + 'static) -> Self {
        let id = widget.id();
        let mut root: Box<dyn Widget> = Box::new(widget);
        let frame = render(&mut root, &ThemeManager::default());
        Self { root, id, frame }
    }
    fn settle(&mut self) {
        for _ in 0..30 {
            tick_child(self.root.as_mut(), 0.016);
        }
        self.frame = render(&mut self.root, &ThemeManager::default());
    }
    fn send(&mut self, event: DomEvent) {
        let rect = *self.frame.boxes.get(&self.id).expect("laid out");
        self.root.handle_event(&event, rect);
    }
    fn click(&mut self) {
        let rect = *self.frame.boxes.get(&self.id).expect("laid out");
        let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        self.send(DomEvent::pointer_down(x, y, 0));
        self.send(DomEvent::pointer_up(x, y, 0));
        self.send(DomEvent::click(x, y));
    }
    fn enter(&mut self) {
        self.send(DomEvent::new(DomEventKind::KeyDown {
            key_code: vk::Enter,
            shift: false,
            ctrl: false,
            alt: false,
        }));
        self.send(DomEvent::new(DomEventKind::KeyUp {
            key_code: vk::Enter,
        }));
    }
    fn accessibility_click(&mut self) {
        let mut manager = InteractionManager::new();
        assert!(dispatch_semantic_action(
            &SemanticAction::Click(self.id),
            &mut self.root,
            &mut manager,
            &self.frame.hits,
            &self.frame.boxes,
        ));
    }
    fn get<W: 'static>(&self) -> &W {
        self.root.as_any().downcast_ref::<W>().expect("the control")
    }
}

type Log<T> = Rc<RefCell<Vec<T>>>;

fn log<T: 'static>() -> (Log<T>, Log<T>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    (Rc::clone(&log), log)
}

#[test]
fn switch_calls_on_change_once_per_user_toggle() {
    let (seen, sink) = log::<bool>();
    let mut page =
        Page::new(Md3Switch::new(false).with_on_change(move |on| sink.borrow_mut().push(on)));
    page.click();
    assert_eq!(*seen.borrow(), [true], "pointer");
    page.enter();
    assert_eq!(*seen.borrow(), [true, false], "keyboard");
    page.settle();
    page.accessibility_click();
    assert_eq!(*seen.borrow(), [true, false, true], "accessibility action");
    assert!(page.get::<Md3Switch>().is_selected);
}

#[test]
fn switch_programmatic_and_signal_changes_do_not_call_on_change() {
    let owner = Owner::new();
    let on = Signal::new_in(&owner, false);
    let (seen, sink) = log::<bool>();
    let mut page = Page::new(Md3Switch::new(on).with_on_change(move |v| sink.borrow_mut().push(v)));
    on.set(true);
    page.settle();
    assert!(page.get::<Md3Switch>().is_selected, "the signal flipped it");
    let switch = page
        .root
        .as_any_mut()
        .downcast_mut::<Md3Switch>()
        .expect("switch");
    switch.set_selected(false);
    switch.toggle();
    assert!(
        seen.borrow().is_empty(),
        "no user toggle: {:?}",
        seen.borrow()
    );
}

#[test]
fn switch_writes_the_signal_before_the_callback() {
    let owner = Owner::new();
    let on = Signal::new_in(&owner, false);
    let (seen, sink) = log::<(bool, bool)>();
    let mut page = Page::new(Md3Switch::new(on).with_on_change(move |v| {
        sink.borrow_mut().push((v, on.get_untracked()));
    }));
    page.click();
    assert_eq!(*seen.borrow(), [(true, true)]);
}

#[test]
fn checkbox_calls_on_change_once_per_user_toggle() {
    let (seen, sink) = log::<CheckState>();
    let mut page = Page::new(
        Md3Checkbox::new(CheckState::Indeterminate)
            .with_label("All")
            .with_on_change(move |s| sink.borrow_mut().push(s)),
    );
    page.click();
    page.enter();
    page.settle();
    page.accessibility_click();
    assert_eq!(
        *seen.borrow(),
        [
            CheckState::Unchecked,
            CheckState::Checked,
            CheckState::Unchecked
        ]
    );
}

#[test]
fn checkbox_programmatic_and_signal_changes_do_not_call_on_change() {
    let owner = Owner::new();
    let state = Signal::new_in(&owner, CheckState::Unchecked);
    let (seen, sink) = log::<CheckState>();
    let mut page =
        Page::new(Md3Checkbox::new(state).with_on_change(move |s| sink.borrow_mut().push(s)));
    state.set(CheckState::Checked);
    page.settle();
    assert_eq!(page.get::<Md3Checkbox>().state, CheckState::Checked);
    let checkbox = page
        .root
        .as_any_mut()
        .downcast_mut::<Md3Checkbox>()
        .expect("checkbox");
    checkbox.set_state(CheckState::Indeterminate);
    checkbox.toggle();
    assert!(seen.borrow().is_empty());
    page.click();
    assert_eq!(*seen.borrow(), [CheckState::Checked]);
    assert_eq!(state.get_untracked(), CheckState::Checked, "written back");
}

#[test]
fn filter_chip_selection_is_two_way_and_on_change_fires_on_user_toggles_only() {
    let owner = Owner::new();
    let selected = Signal::new_in(&owner, false);
    let (seen, sink) = log::<bool>();
    let mut page = Page::new(
        Md3Chip::filter("Vegan")
            .with_selected(selected)
            .with_on_change(move |v| sink.borrow_mut().push(v)),
    );
    page.click();
    assert_eq!(*seen.borrow(), [true]);
    assert!(selected.get_untracked(), "the user toggle is written back");

    selected.set(false);
    page.settle();
    assert!(
        !page.get::<Md3Chip>().is_selected(),
        "the chip follows the signal"
    );
    let chip = page
        .root
        .as_any_mut()
        .downcast_mut::<Md3Chip>()
        .expect("chip");
    chip.set_is_selected(true);
    assert!(
        selected.get_untracked(),
        "a programmatic set writes the signal"
    );
    assert_eq!(*seen.borrow(), [true], "no callback without the user");
    page.settle();
    page.enter();
    assert_eq!(*seen.borrow(), [true, false]);
}

#[test]
fn chip_with_selected_takes_a_plain_bool() {
    assert!(Md3Chip::filter("a").with_selected(true).is_selected());
    assert!(!Md3Chip::filter("a").with_selected(false).is_selected());
}

#[test]
fn toggleable_icon_button_selection_is_two_way_like_the_chip() {
    use iron_controls::icon_button::Md3IconButton;
    let owner = Owner::new();
    let selected = Signal::new_in(&owner, false);
    let (seen, sink) = log::<bool>();
    let mut page = Page::new(
        Md3IconButton::new("favorite_border", "Favorite")
            .toggleable(Some("favorite"))
            .with_selected(selected)
            .with_on_change(move |v| sink.borrow_mut().push(v)),
    );
    page.click();
    assert_eq!(*seen.borrow(), [true]);
    assert!(selected.get_untracked(), "the user toggle is written back");

    selected.set(false);
    page.settle();
    assert!(
        !page.get::<Md3IconButton>().is_selected(),
        "the button follows the signal"
    );
    let button = page
        .root
        .as_any_mut()
        .downcast_mut::<Md3IconButton>()
        .expect("icon button");
    button.set_selected(true);
    assert!(
        selected.get_untracked(),
        "a programmatic set writes the signal"
    );
    assert_eq!(*seen.borrow(), [true], "no callback without the user");
    page.settle();
    page.enter();
    assert_eq!(*seen.borrow(), [true, false]);
    assert!(!selected.get_untracked());
}

#[test]
fn icon_button_with_selected_takes_a_plain_bool_and_makes_a_toggle() {
    use iron_controls::icon_button::Md3IconButton;
    assert!(Md3IconButton::new("star", "Star")
        .with_selected(true)
        .is_selected());
    assert!(!Md3IconButton::new("star", "Star")
        .toggleable(None)
        .is_selected());
}
