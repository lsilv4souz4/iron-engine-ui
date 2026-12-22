//! A component under an effect the app wrote.
//!
//! [`Md3ShaderEffect`] applies an [`EffectShader`] to its content: a change
//! of color, a distortion or a layer, in WGSL (see
//! [`shader_effect`](iron_engine_core::scene::shader_effect) for what the
//! source may use). It needs the wgpu renderer; elsewhere the content is drawn
//! without the effect, and the host logs why.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use crate::prelude::*;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::scene::shader_effect::SHADER_VALUES;
use iron_engine_core::scene::{EffectShader, GroupEffects, ShaderEffect};

/// The number the clock writes.
const CLOCK: usize = SHADER_VALUES - 1;

/// Content seen through an [`EffectShader`] (see the [module](self)). The
/// content keeps its own size, focus and touch.
///
/// ```
/// use iron_components::widgets::{Md3ShaderEffect, Md3Text};
/// use iron_engine_core::scene::EffectShader;
///
/// let wave = EffectShader::new(
///     "fn effect(at: vec2<f32>) -> vec4<f32> {
///         let lift = sin(at.x / 18.0 + value(15) * 4.0) * value(0);
///         return layer(at + vec2<f32>(0.0, lift));
///     }",
/// );
/// let flag = Md3ShaderEffect::new(&wave, Md3Text::new("Iron"))
///     .with_values(vec![6.0])
///     .with_reach(6.0)
///     .with_clock(true);
/// ```
#[derive(Debug)]
pub struct Md3ShaderEffect {
    inner: FlexContainer,
    effects: Arc<GroupEffects>,
    /// What the watched property holds.
    wanted: Rc<RefCell<Vec<f32>>>,
    watch: Watch,
    /// Whether the clock was asked to run, and what watches it.
    clock: Rc<Cell<bool>>,
    clock_watch: Watch,
    reduced_motion: bool,
    /// It was drawn, so the clock may run.
    painted: Cell<bool>,
}

impl Md3ShaderEffect {
    /// `content` through `shader`, with every number 0.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(shader: &EffectShader, content: impl Widget + 'static) -> Self {
        Self {
            inner: FlexContainer::col().with_child(content),
            effects: Arc::new(GroupEffects {
                shader: Some(ShaderEffect::new(shader)),
                ..Default::default()
            }),
            wanted: Rc::default(),
            watch: Watch::new(|| {}),
            clock: Rc::default(),
            clock_watch: Watch::new(|| {}),
            reduced_motion: false,
            painted: Cell::new(false),
        }
    }

    /// The numbers of the effect, read by `value(0)` on; a signal keeps them
    /// current (builder).
    #[must_use]
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_values(mut self, values: impl Into<Prop<Vec<f32>>>) -> Self {
        let values = values.into();
        *self.wanted.borrow_mut() = values.get_untracked().unwrap_or_default();
        let read = self.wanted.clone();
        self.watch = Watch::new(move || {
            if let Some(values) = values.try_get() {
                *read.borrow_mut() = values;
            }
        });
        if let Some(flags) = self.inner.dirty_flags().cloned() {
            self.watch = self.watch.marking(flags, Dirty::TICK);
        }
        self.apply(0.0);
        self
    }

    /// How far past the content the effect draws, dp (builder).
    #[must_use]
    pub fn with_reach(mut self, reach: f32) -> Self {
        if let Some(effect) = &mut Arc::make_mut(&mut self.effects).shader {
            effect.reach = reach;
        }
        self
    }

    /// Adds up in `value(15)` the seconds the component is on the screen while
    /// `on` (builder). It draws a frame per refresh, so a signal that turns it
    /// off saves energy; reduced motion stops it.
    #[must_use]
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_clock(mut self, on: impl Into<Prop<bool>>) -> Self {
        let on = on.into();
        self.clock.set(on.get_untracked().unwrap_or(false));
        let read = self.clock.clone();
        self.clock_watch = Watch::new(move || {
            if let Some(on) = on.try_get() {
                read.set(on);
            }
        });
        if let Some(flags) = self.inner.dirty_flags().cloned() {
            self.clock_watch = self.clock_watch.marking(flags, Dirty::TICK);
        }
        self
    }

    /// Sets the layout style of the box (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.inner.style = style;
        self
    }

    /// The numbers of the effect now.
    pub fn values(&self) -> [f32; SHADER_VALUES] {
        let effect = self.effects.shader.as_ref();
        effect.map_or([0.0; SHADER_VALUES], |e| e.values)
    }

    /// Brings the numbers up to date after `dt` seconds; `true` when one
    /// changed.
    fn apply(&mut self, dt: f32) -> bool {
        let mut now = [0.0; SHADER_VALUES];
        for (slot, value) in now.iter_mut().zip(self.wanted.borrow().iter()) {
            *slot = *value;
        }
        let before = self.values();
        // A clock that stopped keeps its time.
        if let (Some(slot), Some(old)) = (now.get_mut(CLOCK), before.get(CLOCK)) {
            if *old > 0.0 || dt > 0.0 {
                *slot = old + dt;
            }
        }
        if now == before {
            return false;
        }
        if let Some(effect) = &mut Arc::make_mut(&mut self.effects).shader {
            effect.values = now;
        }
        self.inner.mark_dirty(Dirty::PAINT);
        true
    }

    fn runs(&self) -> bool {
        self.clock.get() && !self.reduced_motion && self.painted.get()
    }
}

impl Widget for Md3ShaderEffect {
    iron_engine_core::delegate_widget! {
        inner;
        fn paint_effects(&self) -> Option<&Arc<GroupEffects>> {
            self.painted.set(true);
            Some(&self.effects)
        }
        fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
            self.watch.set_wake(wake.clone());
            self.clock_watch.set_wake(wake.clone());
            self.inner.set_wakeup_notifier(wake);
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.reduced_motion = reduced;
            self.inner.set_reduced_motion(reduced);
        }
        fn tick_idle(&self) -> bool {
            !self.watch.is_pending()
                && !self.clock_watch.is_pending()
                && !self.runs() && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let changed = self.watch.take();
            self.clock_watch.take();
            let moving = self.runs();
            let moved = (changed || moving) && self.apply(if moving { dt } else { 0.0 });
            tick_child(&mut self.inner, dt) || moved
        }
    }
}
