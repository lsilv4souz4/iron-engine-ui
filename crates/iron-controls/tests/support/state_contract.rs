//! Shared by the style-by-state tests of every component crate (included
//! with `#[path]`): a widget on a stage and the contract every component
//! with a style slot keeps.

#![allow(dead_code)]

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, Widget};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::{paint, paint_all, render};
use md3_design::app_style::{FillRole, StateKind, StatePatch, StyleSlot};
use md3_design::color::Argb;

pub fn linear(c: Argb) -> [f32; 4] {
    c.to_linear_f32_rgba()
}

/// A widget laid out in a frame, with its box.
pub struct Stage {
    pub root: Box<dyn Widget>,
    pub rect: LayoutRect,
}

impl Stage {
    pub fn new(widget: impl Widget + 'static, theme: &ThemeManager) -> Self {
        Self::boxed(Box::new(widget), theme)
    }
    pub fn boxed(mut root: Box<dyn Widget>, theme: &ThemeManager) -> Self {
        let id = root.id();
        let rendered = render(&mut root, theme);
        let rect = *rendered.boxes.get(&id).expect("the widget has a box");
        Self { root, rect }
    }
    /// Sends `event` to the widget the way the tree does: a handled event
    /// marks the widget, which is what lets the scheduler tick it.
    pub fn send(&mut self, event: DomEvent) {
        let id = self.root.id();
        self.root.dispatch_event_to_target(id, &event, self.rect);
    }
    pub fn hover(&mut self) {
        self.send(DomEvent::pointer_move(self.rect.x + 4.0, self.rect.y + 4.0));
    }
    /// The pointer goes away, as the host tells it: a move outside the box
    /// and the leave event.
    pub fn leave(&mut self) {
        self.send(DomEvent::pointer_move(
            self.rect.x - 50.0,
            self.rect.y - 50.0,
        ));
        self.send(DomEvent::new(DomEventKind::PointerLeave));
    }
    pub fn press(&mut self) {
        self.send(DomEvent::pointer_down(
            self.rect.x + 4.0,
            self.rect.y + 4.0,
            0,
        ));
    }
    /// One frame of the scheduler: an idle widget ([`Widget::tick_idle`]) is
    /// not visited, so a fade only runs when the component asked for the
    /// frame. Returns whether the widget asks for another one.
    pub fn step(&mut self) -> bool {
        tick_child(self.root.as_mut(), 0.016)
    }
    pub fn settle(&mut self) {
        for _ in 0..240 {
            self.step();
        }
    }
    pub fn paint(&self, theme: &ThemeManager) -> GpuPrimitiveInstance {
        paint(&*self.root, self.rect, theme)
    }
    pub fn paint_all(&self, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
        paint_all(&*self.root, self.rect, theme)
    }
}

/// Builds the component under the contract.
pub type Make = Box<dyn Fn() -> Box<dyn Widget>>;

/// The contract every component with a style slot keeps, checked on every
/// primitive it paints:
///
/// 1. With no state patch for its slot it paints the same, at rest, hovered
///    and pressed, as under a theme that styles another slot.
/// 2. A hover patch of the theme for its slot fades in (the first frame does
///    not show the patch color yet), settles on the patch and goes away when
///    the pointer leaves.
/// 3. The frames come from the scheduler: the component asks for them while
///    the style changes (it is not idle in the middle of a fade) and stops
///    asking once the style is settled.
pub fn keeps_the_state_contract(name: &str, slot: StyleSlot, make: &dyn Fn() -> Box<dyn Widget>) {
    let plain = ThemeManager::default();
    let mut other = ThemeManager::default();
    let elsewhere = if slot == StyleSlot::Card {
        StyleSlot::Dialog
    } else {
        StyleSlot::Card
    };
    other.set_slot_state(
        elsewhere,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    let mut a = Stage::boxed(make(), &plain);
    let mut b = Stage::boxed(make(), &other);
    for step in 0..3 {
        match step {
            0 => {}
            1 => (a.hover(), b.hover()).0,
            _ => (a.press(), b.press()).0,
        }
        a.step();
        b.step();
        assert_eq!(
            a.paint_all(&plain),
            b.paint_all(&other),
            "{name}: step {step}"
        );
    }

    // A color no component paints by itself.
    let probe = Argb::from_rgb(1, 200, 99);
    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, StateKind::Hovered, StatePatch::NONE.fill_color(probe));
    let shows = |stage: &Stage| {
        stage
            .paint_all(&theme)
            .iter()
            .any(|p| p.bg_color == linear(probe))
    };
    let mut stage = Stage::boxed(make(), &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&stage), "{name}: the probe shows at rest");
    stage.hover();
    stage.step();
    assert!(
        !shows(&stage),
        "{name}: no fade, the patch shows on the first frame"
    );
    assert_ne!(
        stage.paint_all(&theme),
        rest,
        "{name}: the hover changed nothing"
    );
    stage.settle();
    assert!(shows(&stage), "{name}: the hover patch does not show");
    assert!(
        !stage.step(),
        "{name}: still asks for frames with the style settled"
    );
    stage.leave();
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest, "{name}: back at rest");
    assert!(!stage.step(), "{name}: still asks for frames at rest");
}
