//! Dedicated tests: card, carousel and snackbar. Carousel arrows, Enter and
//! Escape on the snackbar, roles and idleness.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CardVariant, CarouselController, Md3Button, Md3Card, Md3Carousel, Md3Snackbar,
    SnackbarController, SnackbarMessage, SnackbarResult,
};

const W: f32 = 400.0;
const H: f32 = 240.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

fn press(w: &mut dyn Widget, code: u32) {
    w.handle_event(&key(code), rect());
}

fn pages() -> Vec<Box<dyn Widget>> {
    ["One", "Two", "Three"]
        .into_iter()
        .map(|t| Box::new(Md3Button::new(t, ButtonVariant::Filled)) as Box<dyn Widget>)
        .collect()
}

#[test]
fn card_keeps_its_child_reachable_in_the_a11y_tree() -> Result<(), String> {
    let mut card =
        Md3Card::new(CardVariant::Outlined).with_child(Md3Button::new("Open", ButtonVariant::Text));
    let r = std_layout(&mut card, W)?;
    let q = A11yQuery::of_widget(&card, r);
    let child = q
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("card button vanished from the tree")?;
    assert_eq!(child.label.as_deref(), Some("Open"));
    Ok(())
}

#[test]
fn carousel_arrows_move_selection_and_a11y_is_a_list() -> Result<(), String> {
    let controller = CarouselController::default();
    let mut carousel = Md3Carousel::new(pages(), controller.clone());
    let r = std_layout(&mut carousel, W)?;
    focus(&mut carousel);
    press(&mut carousel, RIGHT);
    assert_eq!(controller.selected(), 1, "Right advances the page");
    press(&mut carousel, LEFT);
    assert_eq!(controller.selected(), 0, "Left goes back a page");
    let q = A11yQuery::of_widget(&carousel, r);
    assert!(!q.by_role(AccessibilityRole::List).is_empty(), "List role");
    Ok(())
}

#[test]
fn snackbar_enter_performs_action_and_escape_dismisses() -> Result<(), String> {
    let results = Rc::new(RefCell::new(Vec::new()));
    let controller = SnackbarController::new();
    let sink = results.clone();
    controller.set_on_result(move |_, res| sink.borrow_mut().push(res));

    controller.show(SnackbarMessage::new("File deleted").with_action("Undo"));
    let mut snack = Md3Snackbar::new(controller.clone());
    std_layout(&mut snack, W)?;
    focus(&mut snack);
    press(&mut snack, ENTER);
    assert!(
        matches!(
            results.borrow().last(),
            Some(SnackbarResult::ActionPerformed)
        ),
        "Enter runs the action"
    );

    controller.show(SnackbarMessage::new("Saved").with_dismiss_action());
    std_layout(&mut snack, W)?;
    focus(&mut snack);
    press(&mut snack, ESCAPE);
    assert!(
        matches!(results.borrow().last(), Some(SnackbarResult::Dismissed)),
        "Escape dismisses the message"
    );
    Ok(())
}

#[test]
fn snackbar_message_is_a_status_without_live_region_node() -> Result<(), String> {
    let controller = SnackbarController::new();
    controller.show(SnackbarMessage::new("Done"));
    let mut snack = Md3Snackbar::new(controller);
    let r = std_layout(&mut snack, W)?;
    let node = snack.accessibility_node(r).ok_or("snackbar without node")?;
    // `Status`, as the info toasts of Md3ToastHost.
    assert_eq!(node.role, AccessibilityRole::Status);
    assert_eq!(node.live, None, "announcement goes through announce()");
    Ok(())
}

#[test]
fn card_carousel_and_idle_snackbar_are_idle_once_settled() -> Result<(), String> {
    let mut card = Md3Card::new(CardVariant::Filled);
    assert_idle(&mut card, rect())?;
    let mut carousel = Md3Carousel::new(pages(), CarouselController::default());
    assert_idle(&mut carousel, rect())?;
    let mut snack = Md3Snackbar::new(SnackbarController::new());
    assert_idle(&mut snack, rect())
}
