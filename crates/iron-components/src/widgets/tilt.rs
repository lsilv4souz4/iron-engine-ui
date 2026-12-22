//! Components that turn in space: a card with two sides and a surface that
//! leans towards the pointer.
use std::cell::Cell;
use std::ops::ControlFlow;
use std::rc::Rc;

use crate::prelude::*;
use iron_engine_core::core::animation::SpringTrack;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::css::flexbox::LayoutPosition;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::{LayoutEngine, NodeId};
use std::f32::consts::{FRAC_PI_2, PI};

use super::transform_view::Md3Transform;

/// One side of the card, turned by the angle the card shares.
#[derive(Debug)]
struct Side {
    view: Md3Transform,
    angle: Rc<Cell<f32>>,
    back: bool,
}

impl Side {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(content: impl Widget + 'static, angle: &Rc<Cell<f32>>, back: bool) -> Self {
        let full = || CssValue::Percent(100.0);
        let mut style = FlexDivStyle::col().with_width(full());
        if back {
            style = style.with_height(full());
            style.position = LayoutPosition::Absolute;
        }
        let mut side = Self {
            view: Md3Transform::new(Affine2::IDENTITY, content)
                .with_pivot([0.5, 0.5])
                .with_layout_style(style),
            angle: angle.clone(),
            back,
        };
        side.turn();
        side
    }

    fn is_shown(&self) -> bool {
        (self.angle.get() > FRAC_PI_2) == self.back
    }

    /// The tilt of this side: edge-on, which neither draws nor answers to
    /// the pointer, while the other one is seen.
    fn tilt(&self) -> Tilt {
        let angle = match (self.is_shown(), self.back) {
            (false, _) => FRAC_PI_2,
            (true, false) => self.angle.get(),
            (true, true) => self.angle.get() - PI,
        };
        Tilt::new(0.0, angle)
    }

    fn turn(&mut self) {
        let tilt = self.tilt();
        if self.view.tilt != tilt {
            self.view.tilt = tilt;
            self.view.mark_dirty(Dirty::PAINT);
        }
    }
}

impl Widget for Side {
    iron_engine_core::delegate_widget! {
        view;
        fn retained_layout(&self) -> bool {
            self.view.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.view.layout_clean()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.view.laid_out(engine, ctx)
        }
        fn tick_idle(&self) -> bool {
            self.view.tilt == self.tilt() && self.view.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            self.turn();
            tick_child(&mut self.view, dt)
        }
    }
}

/// A card with two sides that turns over when `flipped` changes.
///
/// The front gives the size and the back fills it. Only the side in view
/// answers to the pointer, the keyboard and assistive technology. Reduced
/// motion changes sides at once.
///
/// ```ignore
/// let flipped = Signal::new(false);
/// Md3FlipCard::new(summary, details, flipped)
/// ```
#[derive(Debug)]
pub struct Md3FlipCard {
    inner: FlexContainer,
    flipped: Signal<bool>,
    angle: Rc<Cell<f32>>,
    turn: SpringTrack,
    watch: Watch,
    reduced_motion: bool,
}

impl Md3FlipCard {
    /// A card that shows `front`, and `back` while `flipped` is on.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(
        front: impl Widget + 'static,
        back: impl Widget + 'static,
        flipped: Signal<bool>,
    ) -> Self {
        let start = if flipped.get_untracked() { PI } else { 0.0 };
        let angle = Rc::new(Cell::new(start));
        let inner = FlexContainer::col()
            .with_child(Side::new(front, &angle, false))
            .with_child(Side::new(back, &angle, true));
        let flags = inner.dirty_flags().cloned().unwrap_or_default();
        Self {
            inner,
            flipped,
            angle,
            turn: SpringTrack::new(start, SpringPreset::DefaultSpatial),
            watch: Watch::new(move || {
                flipped.get();
            })
            .marking(flags, Dirty::TICK),
            reduced_motion: false,
        }
    }

    /// Sets the style of the card's box (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.inner.style = style;
        self
    }

    /// How far the card is turned, in radians: 0 shows the front and π the
    /// back.
    pub fn angle(&self) -> f32 {
        self.angle.get()
    }

    fn advance(&mut self, dt: f32) -> bool {
        self.watch.take();
        let target = if self.flipped.get_untracked() {
            PI
        } else {
            0.0
        };
        if self.reduced_motion {
            self.turn.snap_to(target);
        } else {
            self.turn.set_target(target);
            self.turn.tick(dt);
        }
        // A spring that goes past the end would show the other side again.
        let angle = self.turn.value().clamp(0.0, PI);
        let moved = self.angle.replace(angle) != angle;
        if moved {
            self.inner.mark_dirty(Dirty::PAINT);
        }
        moved || self.turn.is_active()
    }
}

impl Widget for Md3FlipCard {
    iron_engine_core::delegate_widget! {
        inner;
        fn visit_semantic_children<'a>(
            &'a self,
            visit: &mut dyn FnMut(&'a dyn Widget) -> ControlFlow<()>,
        ) {
            let shown = usize::from(self.angle.get() > FRAC_PI_2);
            if let Some(side) = self.inner.children.get(shown) {
                let _ = visit(side.as_ref());
            }
        }
        fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
            self.watch.set_wake(wake.clone());
            self.inner.set_wakeup_notifier(wake);
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.reduced_motion = reduced;
            self.inner.set_reduced_motion(reduced);
        }
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.turn.set_motion(&ctx.motion);
            self.inner.laid_out(engine, ctx)
        }
        fn tick_idle(&self) -> bool {
            !self.watch.is_pending() && !self.turn.is_active() && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let turning = self.advance(dt);
            tick_child(&mut self.inner, dt) || turning
        }
    }
}

/// Wraps a component and leans it towards the pointer, as a card in the hand.
///
/// It comes back when the pointer leaves. Reduced motion keeps it still.
#[derive(Debug)]
pub struct Md3HoverTilt {
    view: Md3Transform,
    max_angle: f32,
    lean: [SpringTrack; 2],
    rect: Cell<LayoutRect>,
    reduced_motion: bool,
}

impl Md3HoverTilt {
    /// Leans `content` by up to 8 degrees.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(content: impl Widget + 'static) -> Self {
        let still = || SpringTrack::new(0.0, SpringPreset::FastSpatial);
        Self {
            view: Md3Transform::new(Affine2::IDENTITY, content).with_pivot([0.5, 0.5]),
            max_angle: 8.0_f32.to_radians(),
            lean: [still(), still()],
            rect: Cell::default(),
            reduced_motion: false,
        }
    }

    /// The angle at the edges, in radians (builder): at most 30 degrees.
    #[must_use]
    pub fn with_max_angle(mut self, angle: f32) -> Self {
        if angle.is_finite() {
            self.max_angle = angle.clamp(0.0, 30.0_f32.to_radians());
        }
        self
    }

    /// Sets the style of the inner container (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.view = self.view.with_layout_style(style);
        self
    }

    /// The tilt in force.
    pub fn tilt(&self) -> Tilt {
        self.view.tilt
    }

    /// Leans towards the window position `at`; upright with `None`. Whether
    /// it starts to move.
    fn lean_to(&mut self, at: Option<[f32; 2]>) -> bool {
        let rect = self.rect.get();
        let towards = |v: f32, start: f32, size: f32| {
            ((v - start) / size.max(1.0) * 2.0 - 1.0).clamp(-1.0, 1.0) * self.max_angle
        };
        let [x, y] = match at {
            Some([px, py]) if !self.reduced_motion => [
                // The edge under the pointer goes away from the viewer.
                -towards(py, rect.y, rect.height),
                towards(px, rect.x, rect.width),
            ],
            _ => [0.0; 2],
        };
        let [lean_x, lean_y] = &mut self.lean;
        lean_x.set_target(x);
        lean_y.set_target(y);
        let moving = lean_x.is_active() || lean_y.is_active();
        if moving {
            self.view.mark_dirty(Dirty::TICK);
        }
        moving
    }
}

impl Widget for Md3HoverTilt {
    iron_engine_core::delegate_widget! {
        view;
        // The pointer leans it over any part of it, not only its controls.
        fn is_hit_testable(&self) -> bool {
            true
        }
        fn paint_projection(&self, rect: LayoutRect) -> Option<Projective2> {
            self.rect.set(rect);
            self.view.paint_projection(rect)
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            let response = self.view.dispatch_event_to_target(target, event, rect);
            let leaning = match event.kind {
                DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                    self.lean_to(Some([event.client_x, event.client_y]))
                }
                DomEventKind::PointerLeave => self.lean_to(None),
                _ => false,
            };
            match response {
                EventResponse::Ignored if leaning => EventResponse::Handled,
                other => other,
            }
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.reduced_motion = reduced;
            if reduced {
                self.lean_to(None);
            }
            self.view.set_reduced_motion(reduced);
        }
        fn retained_layout(&self) -> bool {
            self.view.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.view.layout_clean()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            for lean in &mut self.lean {
                lean.set_motion(&ctx.motion);
            }
            self.view.laid_out(engine, ctx)
        }
        fn tick_idle(&self) -> bool {
            !self.lean.iter().any(SpringTrack::is_active) && self.view.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let [x, y] = &mut self.lean;
            let tilt = Tilt::new(x.tick(dt), y.tick(dt));
            let moving = x.is_active() || y.is_active();
            if self.view.tilt != tilt {
                self.view.tilt = tilt;
                self.view.mark_dirty(Dirty::PAINT);
            }
            tick_child(&mut self.view, dt) || moving
        }
    }
}
