//! A backdrop of colors that flow over a grid of points.
//!
//! [`Md3MeshGradient`] paints a [`MeshGradient`] behind its content. Read
//! from a signal, it glides from one gradient to the next; with a drift, its
//! inner points wander slowly while it is on the screen.
use std::cell::{Cell, RefCell};
use std::f32::consts::TAU;
use std::rc::Rc;

use crate::prelude::*;
use iron_engine_core::core::animation::SpringTrack;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::layout::{LayoutEngine, NodeId};
use iron_engine_core::scene::paint::{append_paint, PaintCommand};
use iron_engine_core::scene::{BoxMask, BoxStyle, MeshGradient, VectorHandle};
use md3_design::tokens::CornerRadius4;

/// Seconds a point takes to go around its place.
const DRIFT_SECONDS: f32 = 14.0;
/// How far a full drift takes a point, in cells of the grid.
const DRIFT_REACH: f32 = 0.38;

/// What was recorded for the last paint.
#[derive(Debug)]
struct Recorded {
    mesh: MeshGradient,
    size: [f32; 2],
    scene: VectorHandle,
}

/// Content over a gradient whose colors flow between the points of a grid
/// (see the [module](self)).
///
/// The gradient fills the box of the content. Reduced motion shows a new
/// gradient at once and keeps the points in place.
#[derive(Debug)]
pub struct Md3MeshGradient {
    inner: FlexContainer,
    /// The gradient the watched property holds.
    wanted: Rc<RefCell<MeshGradient>>,
    watch: Watch,
    from: MeshGradient,
    to: MeshGradient,
    way: SpringTrack,
    drift: f32,
    /// Seconds of drift.
    clock: f32,
    reduced_motion: bool,
    recorded: RefCell<Option<Recorded>>,
    /// Its place in the last paint; nothing drifts before one.
    painted: Cell<bool>,
}

impl Md3MeshGradient {
    /// `mesh` behind `content`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(mesh: impl Into<Prop<MeshGradient>>, content: impl Widget + 'static) -> Self {
        let mesh = mesh.into();
        let start = mesh
            .get_untracked()
            .unwrap_or_else(|| MeshGradient::new(2, Vec::new()));
        let wanted = Rc::new(RefCell::new(start.clone()));
        let inner = FlexContainer::col().with_child(content);
        let flags = inner.dirty_flags().cloned().unwrap_or_default();
        let read = wanted.clone();
        let watch = Watch::new(move || {
            if let Some(mesh) = mesh.try_get() {
                *read.borrow_mut() = mesh;
            }
        })
        .marking(flags, Dirty::TICK);
        Self {
            inner,
            wanted,
            watch,
            from: start.clone(),
            to: start,
            way: SpringTrack::new(1.0, SpringPreset::SlowEffects),
            drift: 0.0,
            clock: 0.0,
            reduced_motion: false,
            recorded: RefCell::default(),
            painted: Cell::new(false),
        }
    }

    /// Lets the inner points wander: 0 keeps them still (the default), 1 is
    /// the widest. It draws a frame per refresh while it is on the screen.
    #[must_use]
    pub fn with_drift(mut self, amount: f32) -> Self {
        if amount.is_finite() {
            self.drift = amount.clamp(0.0, 1.0);
        }
        self
    }

    /// Rounds the corners, content included, by `radius` dp.
    #[must_use]
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        let mask = BoxMask::RoundedRect(CornerRadius4::all(radius.max(0.0)));
        self.inner = self.inner.with_box_style(BoxStyle::new().mask(mask));
        self
    }

    /// Sets the layout style of the box (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.inner.style = style;
        self
    }

    /// The gradient as it is drawn now.
    pub fn shown(&self) -> MeshGradient {
        let mesh = self.from.lerp(&self.to, self.way.value().clamp(0.0, 1.0));
        if self.drift <= 0.0 || self.reduced_motion {
            return mesh;
        }
        self.drifted(mesh)
    }

    fn drifted(&self, mut mesh: MeshGradient) -> MeshGradient {
        let (columns, rows) = (mesh.columns(), mesh.rows());
        let turn = self.clock / DRIFT_SECONDS * TAU;
        for row in 0..rows {
            for column in 0..columns {
                // Each point in its own rhythm, so that none moves with its
                // neighbor; those on a side slide along it.
                let phase = (row * 5 + column * 3) as f32;
                let pace = 1.0 + ((row + 2 * column) % 3) as f32 * 0.25;
                let reach = |side: usize| DRIFT_REACH * self.drift / (side - 1) as f32;
                let free = |at: usize, side: usize| f32::from(at > 0 && at + 1 < side);
                let x = (turn * pace + phase).sin() * reach(columns) * free(column, columns);
                let y = (turn * pace + phase * 1.7).cos() * reach(rows) * free(row, rows);
                if let Some(point) = mesh.point_mut(column, row) {
                    let [px, py] = point.position;
                    point.position = [px + x, py + y];
                }
            }
        }
        mesh
    }

    fn drifts(&self) -> bool {
        self.drift > 0.0 && !self.reduced_motion && self.painted.get()
    }

    fn advance(&mut self, dt: f32) -> bool {
        self.watch.take();
        let mut moved = false;
        if *self.wanted.borrow() != self.to {
            self.from = self.from.lerp(&self.to, self.way.value().clamp(0.0, 1.0));
            self.to = self.wanted.borrow().clone();
            self.way.snap_to(0.0);
            self.way.set_target(1.0);
            moved = true;
        }
        if self.reduced_motion {
            self.way.snap_to(1.0);
        }
        if self.way.is_active() {
            self.way.tick(dt);
            moved = true;
        }
        if self.drifts() {
            self.clock += dt;
            moved = true;
        }
        if moved {
            self.inner.mark_dirty(Dirty::PAINT);
        }
        moved
    }

    fn record(&self, rect: LayoutRect, clip: LayoutRect) -> Option<PaintCommand> {
        let mesh = self.shown();
        let size = [rect.width, rect.height];
        let mut recorded = self.recorded.borrow_mut();
        if !recorded
            .as_ref()
            .is_some_and(|r| r.size == size && r.mesh == mesh)
        {
            let previous = recorded.as_ref().map(|r| r.scene.scene());
            let scene = mesh.scene(size[0], size[1], previous).into_handle();
            *recorded = Some(Recorded { mesh, size, scene });
        }
        recorded.as_ref()?.scene.paint_command(rect, clip)
    }
}

impl Widget for Md3MeshGradient {
    iron_engine_core::delegate_widget! {
        inner;
        fn requires_ordered_paint(&self) -> bool {
            true
        }
        fn paints_self(&self) -> bool {
            true
        }
        fn ordered_paint(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            primitives: &[iron_engine_core::scene::GpuPrimitiveInstance],
            text: &[iron_engine_core::core::widget::TextDrawCommand],
            overlay: bool,
            out: &mut Vec<PaintCommand>,
        ) {
            let _ = theme;
            if !overlay {
                self.painted.set(true);
                out.extend(self.record(rect, clip));
            }
            append_paint(out, primitives, text);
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
            self.way.set_motion(&ctx.motion);
            self.inner.laid_out(engine, ctx)
        }
        fn tick_idle(&self) -> bool {
            !self.watch.is_pending()
                && !self.way.is_active()
                && !self.drifts()
                && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let moving = self.advance(dt);
            tick_child(&mut self.inner, dt) || moving
        }
    }
}
