//! Particles over a component: a burst for a celebration, or a source that
//! stays on as a backdrop.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::prelude::*;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::css::flexbox::LayoutPosition;
use iron_engine_core::scene::paint::{append_paint, PaintCommand};
use iron_engine_core::scene::particles::{ParticleField, ParticleStyle};
use iron_engine_core::scene::{CanvasColor, VectorHandle};
use md3_design::ColorRole;

/// The colors of the theme a component uses when it is given none.
const COLORS: [ColorRole; 4] = [
    ColorRole::Primary,
    ColorRole::Secondary,
    ColorRole::Tertiary,
    ColorRole::PrimaryContainer,
];

/// What is asked of the particles, read by the watch.
#[derive(Debug, Default)]
struct Asked {
    /// Bursts not thrown yet.
    bursts: Cell<u32>,
    /// The source is on.
    running: Cell<bool>,
}

/// The layer of the particles, over the content and out of its way.
#[derive(Debug)]
struct Layer {
    inner: FlexContainer,
    style: ParticleStyle,
    colors: Vec<ColorRole>,
    field: ParticleField,
    asked: Rc<Asked>,
    bursts: Watch,
    running: Watch,
    reduced_motion: bool,
    /// Size of the last paint; nothing is born before one.
    size: Cell<Option<[f32; 2]>>,
    scene: RefCell<Option<VectorHandle>>,
}

impl Layer {
    fn runs(&self) -> bool {
        self.asked.running.get() && self.style.rate > 0.0 && !self.reduced_motion
    }

    fn advance(&mut self, dt: f32) -> bool {
        self.bursts.take();
        self.running.take();
        if self.reduced_motion {
            self.asked.bursts.set(0);
            let shown = !self.field.is_empty();
            self.field.clear();
            return shown;
        }
        let Some(size) = self.size.get() else {
            return false;
        };
        let bursts = self.asked.bursts.replace(0) as usize;
        if bursts > 0 {
            self.field
                .emit(&self.style, bursts * self.style.burst, size);
        }
        let on = self.runs();
        self.field.step(&self.style, dt, on, size) || on
    }
}

impl Widget for Layer {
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
            if !overlay {
                let size = [rect.width, rect.height];
                self.size.set(Some(size));
                let mut kept = self.scene.borrow_mut();
                if self.field.is_empty() {
                    *kept = None;
                } else {
                    let colors: Vec<_> = self
                        .colors
                        .iter()
                        .map(|role| CanvasColor::from_argb(role.color(theme.scheme()).0))
                        .collect();
                    let previous = kept.as_ref().map(VectorHandle::scene);
                    let scene = self.field.scene(&self.style, size, &colors, previous);
                    let scene = scene.into_handle();
                    out.extend(scene.paint_command(rect, clip));
                    *kept = Some(scene);
                }
            }
            append_paint(out, primitives, text);
        }
        fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
            self.bursts.set_wake(wake.clone());
            self.running.set_wake(wake.clone());
            self.inner.set_wakeup_notifier(wake);
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            if self.reduced_motion != reduced {
                self.reduced_motion = reduced;
                self.inner.mark_dirty(Dirty::TICK);
            }
            self.inner.set_reduced_motion(reduced);
        }
        fn tick_idle(&self) -> bool {
            !self.bursts.is_pending()
                && !self.running.is_pending()
                && self.asked.bursts.get() == 0
                && !self.runs()
                && self.field.is_empty()
                && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let moving = self.advance(dt);
            if moving {
                self.inner.mark_dirty(Dirty::PAINT);
            }
            tick_child(&mut self.inner, dt) || moving
        }
    }
}

/// Particles over `content`, which keeps its size, focus and touch.
///
/// ```
/// use iron_components::widgets::{Md3Particles, Md3Text};
/// use iron_engine_core::core::graph::Signal;
/// use iron_engine_core::scene::particles::ParticleStyle;
///
/// let sent = Signal::new(0u32);
/// // Each change of `sent` throws a burst.
/// let card = Md3Particles::new(ParticleStyle::confetti(), Md3Text::new("Order sent"))
///     .with_burst(sent);
/// ```
///
/// At most 1000 live at a time and they take two draw calls. At rest nothing
/// runs; reduced motion shows none.
#[derive(Debug)]
pub struct Md3Particles {
    inner: FlexContainer,
}

impl Md3Particles {
    /// `content` with particles of `style` over it, none until asked for.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(style: ParticleStyle, content: impl Widget + 'static) -> Self {
        let full = || CssValue::Percent(100.0);
        let mut over = FlexDivStyle::col().with_width(full()).with_height(full());
        over.position = LayoutPosition::Absolute;
        let mut inner = FlexContainer::col();
        inner.style = over;
        let mut layers = FlexContainer::col().with_child(content);
        layers.style.position = LayoutPosition::Relative;
        layers.add_child(Layer {
            inner,
            style,
            colors: COLORS.to_vec(),
            field: ParticleField::new(0),
            asked: Rc::default(),
            bursts: Watch::new(|| {}),
            running: Watch::new(|| {}),
            reduced_motion: false,
            size: Cell::new(None),
            scene: RefCell::default(),
        });
        Self { inner: layers }
    }

    fn layer(&mut self) -> Option<&mut Layer> {
        let layer = self.inner.children_mut().last_mut()?;
        layer.as_any_mut().downcast_mut()
    }

    /// Throws a burst each time `count` changes (builder).
    #[must_use]
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_burst(mut self, count: impl Into<Prop<u32>>) -> Self {
        let (count, last) = (count.into(), Cell::new(None));
        if let Some(layer) = self.layer() {
            let asked = layer.asked.clone();
            let watch = Watch::new(move || {
                let Some(next) = count.try_get() else { return };
                if last.replace(Some(next)).is_some_and(|last| last != next) {
                    asked.bursts.set(asked.bursts.get() + 1);
                }
            });
            layer.bursts = match layer.inner.dirty_flags().cloned() {
                Some(flags) => watch.marking(flags, Dirty::TICK),
                None => watch,
            };
        }
        self
    }

    /// Turns the source of [`ParticleStyle::rate`] on and off (builder).
    #[must_use]
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_running(mut self, on: impl Into<Prop<bool>>) -> Self {
        let on = on.into();
        if let Some(layer) = self.layer() {
            let asked = layer.asked.clone();
            asked.running.set(on.get_untracked().unwrap_or(false));
            let watch = Watch::new(move || asked.running.set(on.try_get().unwrap_or(false)));
            layer.running = match layer.inner.dirty_flags().cloned() {
                Some(flags) => watch.marking(flags, Dirty::TICK),
                None => watch,
            };
        }
        self
    }

    /// Colors of the theme the particles take in turn (builder); an empty
    /// list keeps the default ones.
    #[must_use]
    pub fn with_colors(mut self, colors: Vec<ColorRole>) -> Self {
        if let Some(layer) = self.layer().filter(|_| !colors.is_empty()) {
            layer.colors = colors;
        }
        self
    }

    /// Sets the layout style of the box (builder).
    #[must_use]
    pub fn with_layout_style(mut self, mut style: FlexDivStyle) -> Self {
        style.position = LayoutPosition::Relative;
        self.inner.style = style;
        self
    }

    /// Particles on the screen.
    pub fn alive(&self) -> usize {
        let layer = self.inner.children().last();
        let layer = layer.and_then(|layer| layer.as_any().downcast_ref::<Layer>());
        layer.map_or(0, |layer| layer.field.len())
    }
}

impl Widget for Md3Particles {
    iron_engine_core::delegate_widget! { inner; }
}
