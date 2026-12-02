#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! *focus-visible*. The focus ring follows the input that moved the
//! focus: a click gives focus but no ring; a key shows it; an overlay that
//! was opened by the keyboard brings the ring back when it closes (even by a
//! click outside); one opened by a click gives the focus back without a ring.
//! The rule lives in `InteractionManager`, so every widget follows it: the
//! central ring and the widgets' own rings and focus state layers.

use crate::support;
use crate::support::widgets::hit_at;
use support::*;

use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ListItem, Md3Popover, Md3SearchBar, ModalController, PopoverController, SearchViewVariant,
};

const W: f32 = 800.0;
const H: f32 = 600.0;

struct Harness {
    root: Box<dyn Widget>,
    manager: InteractionManager,
    frame: Frame,
}

impl Harness {
    fn new(root: Box<dyn Widget>) -> Self {
        let mut root = root;
        let frame = Frame::draw(&mut root, W, H);
        Self {
            root,
            manager: InteractionManager::new(),
            frame,
        }
    }

    /// Ticks and draws until the tree rests, reconciling focus like the host.
    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..600 {
            let active = self.root.tick(FRAME);
            self.frame = Frame::draw(&mut self.root, W, H);
            self.manager.reconcile_keyboard_focus(
                &mut self.root,
                &self.frame.hits,
                &self.frame.boxes,
            );
            if !active {
                return Ok(());
            }
        }
        Err("did not settle in 600 frames".into())
    }

    fn key(&mut self, code: u32) {
        self.manager.dispatch_keyboard_event(
            &key(code),
            &mut self.root,
            &self.frame.hits,
            &self.frame.boxes,
        );
    }

    fn press(&mut self, x: f32, y: f32) {
        self.manager.on_pointer_down(
            LogicalPoint::new(x, y),
            0,
            &self.frame.hits,
            &mut self.root,
            &self.frame.boxes,
        );
    }

    fn release(&mut self, x: f32, y: f32) {
        self.manager.on_pointer_up(
            LogicalPoint::new(x, y),
            0,
            &self.frame.hits,
            &mut self.root,
            &self.frame.boxes,
        );
    }

    /// A click through the manager, like the host: press and release at the point.
    fn click(&mut self, x: f32, y: f32) {
        self.press(x, y);
        self.release(x, y);
    }

    fn click_widget(&mut self, id: WidgetId) -> Result<(), String> {
        let r = self
            .frame
            .boxes
            .get(&id)
            .copied()
            .ok_or("widget without a box")?;
        let (x, y) = center(r);
        self.click(x, y);
        Ok(())
    }

    fn focused(&self) -> Option<WidgetId> {
        self.manager.focused_widget
    }

    /// Primitives of the central focus ring for the current frame.
    fn ring(&self) -> Vec<GpuPrimitiveInstance> {
        let mut out = Vec::new();
        self.manager.paint_focus_indicator(
            self.root.as_ref(),
            &self.frame.hits,
            &self.frame.boxes,
            &ThemeManager::default(),
            &mut out,
        );
        out
    }
}

fn page(base: impl Widget + 'static) -> Box<dyn Widget> {
    Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0))
                .with_padding(40.0, 0.0, 0.0, 40.0),
        )
        .with_child(base),
    )
}

#[test]
fn a_click_focuses_without_a_ring_and_a_key_shows_it() -> Result<(), String> {
    let button = Md3Button::new("Save", ButtonVariant::Filled);
    let id = button.id;
    let mut h = Harness::new(page(button));
    h.settle()?;
    h.click_widget(id)?;
    h.settle()?;
    assert_eq!(h.focused(), Some(id), "the click gives focus");
    assert!(
        !h.manager.focus_visible(),
        "after a click the focus is not visible"
    );
    assert!(h.ring().is_empty(), "no ring after the click");
    // Any key (not a modifier alone) shows the ring on the focused widget.
    h.key(SPACE);
    h.settle()?;
    assert_eq!(h.focused(), Some(id));
    assert!(h.manager.focus_visible(), "a key shows the focus");
    assert!(!h.ring().is_empty(), "ring after a key");
    // A modifier alone does not.
    h.click_widget(id)?;
    h.key(16);
    assert!(
        !h.manager.focus_visible(),
        "Shift alone does not show the focus"
    );
    Ok(())
}

#[test]
fn tab_shows_the_ring_and_the_next_click_hides_it() -> Result<(), String> {
    let a = Md3Button::new("One", ButtonVariant::Outlined);
    let b = Md3Button::new("Two", ButtonVariant::Outlined);
    let (ia, ib) = (a.id, b.id);
    let mut h = Harness::new(page(
        FlexContainer::new(FlexDivStyle::col().with_gap(8.0))
            .with_child(a)
            .with_child(b),
    ));
    h.settle()?;
    h.key(TAB);
    assert_eq!(h.focused(), Some(ia));
    assert!(!h.ring().is_empty(), "Tab: ring");
    h.key(TAB);
    assert_eq!(h.focused(), Some(ib));
    assert!(!h.ring().is_empty(), "Tab again: the ring follows");
    h.click_widget(ia)?;
    h.settle()?;
    assert_eq!(h.focused(), Some(ia), "the click moves the focus");
    assert!(h.ring().is_empty(), "and the ring goes away");
    Ok(())
}

/// The focus state layer of a button follows the same rule: a clicked button
/// shows no focus layer (only the ring and the layer of hover/press).
#[test]
fn the_focus_state_layer_follows_focus_visible() -> Result<(), String> {
    let button = Md3Button::new("Save", ButtonVariant::Filled);
    let id = button.id;
    let mut h = Harness::new(page(button));
    h.settle()?;
    let layer = |h: &Harness| -> f32 {
        let r = h.frame.boxes[&id];
        h.frame
            .instances
            .iter()
            .find(|p| p.bounds == r.to_array())
            .map_or(0.0, |p| p.state_color[3])
    };
    h.key(TAB);
    h.settle()?;
    assert!(layer(&h) > 0.0, "focused by keyboard: focus layer");
    h.click_widget(id)?;
    // The pointer stays over the button: the hover layer remains; move it away.
    h.manager.on_cursor_moved(
        LogicalPoint::new(W - 1.0, H - 1.0),
        &h.frame.hits,
        &mut h.root,
        &h.frame.boxes,
    );
    h.settle()?;
    assert_eq!(h.focused(), Some(id));
    assert!(
        layer(&h) <= f32::EPSILON,
        "focused by click: no focus layer ({})",
        layer(&h)
    );
    Ok(())
}

fn modal_fixture() -> (Box<dyn Widget>, WidgetId, WidgetId, ModalController) {
    let base = Md3Button::new("Open", ButtonVariant::Outlined);
    let base_id = base.id;
    let ok = Md3Button::new("Apply", ButtonVariant::Filled);
    let ok_id = ok.id;
    let controller = ModalController::new();
    let modal = Md3Modal::new(base, ok, controller.clone())
        .with_light_dismiss(true)
        .with_close_button(false);
    (page(modal), base_id, ok_id, controller)
}

#[test]
fn a_modal_opened_by_the_keyboard_gives_the_ring_back_even_when_a_click_closes_it(
) -> Result<(), String> {
    let (root, base, _ok, controller) = modal_fixture();
    let mut h = Harness::new(root);
    h.settle()?;
    h.key(TAB);
    assert_eq!(h.focused(), Some(base));
    assert!(h.manager.focus_visible());
    controller.open();
    h.settle()?;
    assert_ne!(h.focused(), Some(base), "the focus entered the modal");
    // A click on the scrim closes it: pointer input.
    h.click(5.0, H - 5.0);
    assert!(!controller.is_open(), "a click on the scrim closes");
    assert!(!h.manager.focus_visible(), "the click hides the focus");
    h.settle()?;
    assert_eq!(h.focused(), Some(base), "the focus returns to the trigger");
    assert!(
        h.manager.focus_visible(),
        "opened by keyboard: the ring comes back with the focus"
    );
    assert!(!h.ring().is_empty(), "ring on the trigger");
    Ok(())
}

#[test]
fn a_modal_opened_by_a_click_gives_the_focus_back_without_a_ring() -> Result<(), String> {
    let (root, base, _ok, controller) = modal_fixture();
    let mut h = Harness::new(root);
    h.settle()?;
    h.click_widget(base)?;
    assert_eq!(h.focused(), Some(base));
    assert!(!h.manager.focus_visible());
    controller.open();
    h.settle()?;
    assert_ne!(h.focused(), Some(base), "the focus entered the modal");
    h.click(5.0, H - 5.0);
    assert!(!controller.is_open(), "a click on the scrim closes");
    h.settle()?;
    assert_eq!(h.focused(), Some(base), "the focus returns to the trigger");
    assert!(!h.manager.focus_visible(), "opened by click: no ring");
    assert!(h.ring().is_empty(), "no ring on the trigger");
    // Escape instead of a click is keyboard input: the ring shows.
    controller.open();
    h.settle()?;
    h.key(ESCAPE);
    assert!(!controller.is_open(), "Escape closes");
    h.settle()?;
    assert_eq!(h.focused(), Some(base));
    assert!(h.manager.focus_visible(), "closed by keyboard: ring");
    Ok(())
}

fn popover_fixture() -> (Box<dyn Widget>, WidgetId, PopoverController) {
    let anchor = Md3Button::new("Filter", ButtonVariant::Outlined);
    let anchor_id = anchor.id;
    let content = Md3Button::new("Apply", ButtonVariant::Text);
    let controller = PopoverController::new();
    let popover = Md3Popover::new(anchor, content)
        .with_controller(controller.clone())
        .with_animated_reveal(false);
    (page(popover), anchor_id, controller)
}

/// A popover restores the focus by request (no focus scope): the same rule
/// holds through that path.
#[test]
fn a_popover_opened_by_the_keyboard_gives_the_ring_back_after_a_click_outside() -> Result<(), String>
{
    let (root, anchor, controller) = popover_fixture();
    let mut h = Harness::new(root);
    h.settle()?;
    h.key(TAB);
    assert_eq!(h.focused(), Some(anchor));
    h.key(ENTER);
    h.settle()?;
    assert!(controller.is_open(), "Enter opens");
    assert_ne!(h.focused(), Some(anchor), "the focus entered the popover");
    h.click(W - 5.0, H - 5.0);
    h.settle()?;
    assert!(!controller.is_open(), "a click outside closes");
    assert_eq!(
        h.focused(),
        Some(anchor),
        "the focus returns to the trigger"
    );
    assert!(
        h.manager.focus_visible(),
        "opened by keyboard: the ring comes back"
    );
    assert!(!h.ring().is_empty());
    Ok(())
}

#[test]
fn a_popover_opened_by_a_click_gives_the_focus_back_without_a_ring() -> Result<(), String> {
    let (root, anchor, controller) = popover_fixture();
    let mut h = Harness::new(root);
    h.settle()?;
    h.click_widget(anchor)?;
    h.settle()?;
    assert!(controller.is_open(), "a click opens");
    assert_ne!(h.focused(), Some(anchor), "the focus entered the popover");
    h.click(W - 5.0, H - 5.0);
    h.settle()?;
    assert!(!controller.is_open(), "a click outside closes");
    assert_eq!(
        h.focused(),
        Some(anchor),
        "the focus returns to the trigger"
    );
    assert!(!h.manager.focus_visible(), "opened by click: no ring");
    assert!(h.ring().is_empty());
    Ok(())
}

/// The open search view is painted over the window; the ring must
/// not be drawn at the collapsed bar's box (a stray rectangle on the view).
#[test]
fn the_open_search_view_draws_no_ring_at_the_collapsed_box() -> Result<(), String> {
    let bar = Md3SearchBar::new("Search")
        .with_variant(SearchViewVariant::FullScreen)
        .with_suggestions(vec![ListItem::new("Apple"), ListItem::new("Banana")])
        .with_animated_reveal(false);
    let id = bar.id();
    let mut h = Harness::new(page(bar));
    h.settle()?;
    let collapsed = h.frame.boxes[&id];
    h.key(TAB);
    assert_eq!(h.focused(), Some(id));
    assert!(!h.ring().is_empty(), "closed: ring on the pill");
    h.key(ENTER);
    h.settle()?;
    assert_eq!(h.focused(), Some(id), "open, the bar stays focused");
    let stray = h
        .ring()
        .into_iter()
        .any(|p| p.bounds == collapsed.to_array());
    assert!(!stray, "open: no ring on the closed bar's box");
    assert!(
        h.ring().is_empty(),
        "open: the view shows the focus through the cursor"
    );
    Ok(())
}

/// A press on a widget released elsewhere leaves it at rest.
#[test]
fn a_press_released_elsewhere_leaves_the_button_at_rest() -> Result<(), String> {
    let button = Md3Button::new("Delete", ButtonVariant::Outlined);
    let id = button.id;
    let mut h = Harness::new(page(button));
    h.settle()?;
    let r = h.frame.boxes[&id];
    let (x, y) = center(r);
    h.press(x, y);
    // The state layer fades in: let it settle while the press is held.
    h.settle()?;
    let pressed = h.frame.instances.iter().find(|p| p.bounds == r.to_array());
    assert!(
        pressed.is_some_and(|p| p.state_color[3] > 0.0),
        "pressed: state layer"
    );
    h.manager.on_cursor_moved(
        LogicalPoint::new(W - 1.0, H - 1.0),
        &h.frame.hits,
        &mut h.root,
        &h.frame.boxes,
    );
    h.release(W - 1.0, H - 1.0);
    h.settle()?;
    let rest = h.frame.instances.iter().find(|p| p.bounds == r.to_array());
    assert!(
        rest.is_some_and(|p| p.state_color[3] <= f32::EPSILON),
        "released outside: no pressed layer"
    );
    assert!(h.ring().is_empty(), "released outside: no ring");
    assert!(
        hit_at(&h.frame, x, y) == Some(id),
        "the button stays in place"
    );
    Ok(())
}

/// The thread-wide focus-visible is the last manager's decision. A new
/// manager (another window, a rebuilt one) whose own flag already says
/// "visible" must publish it on its first key, not keep the value a previous
/// manager left after a click: its focused widget would paint no ring or
/// focus layer.
#[test]
fn a_new_manager_publishes_its_focus_visible_on_its_first_key() -> Result<(), String> {
    let mut first = Harness::new(page(Md3Button::new("First", ButtonVariant::Filled)));
    first.click(10.0, 10.0);
    assert!(!iron_engine_ui::core::interaction::focus_visible());
    let mut second = Harness::new(page(Md3Button::new("Segundo", ButtonVariant::Filled)));
    assert!(second.manager.focus_visible());
    second.key(TAB);
    assert!(
        iron_engine_ui::core::interaction::focus_visible(),
        "the second manager's key shows the ring"
    );
    Ok(())
}
