//! Icons that react: they bounce, pulse, wiggle, turn, breathe, light up in
//! sequence, fill, change into another one or draw themselves.
//!
//! [`Md3IconMotion`] wraps any component and moves the icons that component
//! paints itself; the container, the label and the hit area stay put. So one
//! effect serves an [`Md3Icon`](crate::widget_kit::primitives::Md3Icon), an
//! icon button, a list row or a chip, whatever the icon is made of (path data
//! or a Material Symbol).
use std::cell::{Cell, RefCell};
use std::f32::consts::{PI, TAU};
use std::rc::Rc;

use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, TextDrawCommand, Widget};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::{LayoutEngine, LayoutRect, NodeId};
use iron_engine_core::scene::canvas::{CanvasColor, Path2D};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::vector::{
    LineCap, LineJoin, StrokeStyle, VectorDraw, VectorHandle, VectorItem, VectorScene,
};
use iron_engine_core::scene::{Affine2, PaintCommand, PathMeasure, PathTrim};
use md3_design::color::Argb;
use md3_design::motion::ReducedMotion;
use md3_design::MotionTokens;

/// What the icon does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconEffect {
    /// Jumps and lands.
    Bounce,
    /// Fades and comes back.
    Pulse,
    /// Swings from side to side.
    Wiggle,
    /// Makes a full turn; repeating, it turns at a steady speed.
    Rotate,
    /// Swells and settles.
    Breathe,
    /// Lights up from the bottom to the top.
    Sweep,
    /// Changes into the icon the component paints now: the old one shrinks
    /// away while the new one grows in its place.
    Replace,
    /// Fills a Material Symbol while the state is on (its `FILL` axis). Icons
    /// made of path data have no such axis and stay as they are.
    Fill,
    /// Draws the outline and then fills it in; turned off, it is undrawn and
    /// stays hidden. Only path data has an outline to follow: a Material
    /// Symbol fades instead.
    Draw,
}

impl IconEffect {
    /// Seconds one run takes at the theme's normal speed.
    pub fn seconds(self) -> f32 {
        match self {
            Self::Bounce | Self::Wiggle => 0.6,
            Self::Pulse => 0.8,
            Self::Rotate => 0.9,
            Self::Breathe => 1.8,
            Self::Sweep => 1.2,
            Self::Replace | Self::Fill => 0.3,
            Self::Draw => 0.7,
        }
    }

    /// The effect moves between two lasting states instead of running and
    /// coming back.
    fn is_state(self) -> bool {
        matches!(self, Self::Fill | Self::Draw)
    }
}

/// Where the icon is at a moment of its effect.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    /// Shift, in sides of the icon.
    shift: f32,
    scale: [f32; 2],
    /// Radians.
    rotation: f32,
    opacity: f32,
}

impl Pose {
    const REST: Self = Self {
        shift: 0.0,
        scale: [1.0, 1.0],
        rotation: 0.0,
        opacity: 1.0,
    };

    /// The pose at `t` (0 to 1) of a run.
    fn at(effect: IconEffect, t: f32, repeats: bool) -> Self {
        let rise = (PI * t).sin().powi(2);
        match effect {
            IconEffect::Bounce => {
                let squash = 0.12 * (1.0 - (t - 0.5).abs() / 0.12).max(0.0);
                Self {
                    shift: -0.24 * (TAU * t).sin().abs() * (1.0 - t),
                    scale: [1.0 + squash, 1.0 - squash],
                    ..Self::REST
                }
            }
            IconEffect::Pulse => Self {
                scale: [1.0 - 0.05 * rise; 2],
                opacity: 1.0 - 0.6 * rise,
                ..Self::REST
            },
            IconEffect::Wiggle => Self {
                rotation: 0.26 * (2.0 * TAU * t).sin() * (1.0 - t),
                ..Self::REST
            },
            IconEffect::Rotate => Self {
                rotation: TAU * if repeats { t } else { smooth(t) },
                ..Self::REST
            },
            IconEffect::Breathe => Self {
                scale: [1.0 + 0.14 * rise; 2],
                opacity: 1.0 - 0.15 * rise,
                ..Self::REST
            },
            IconEffect::Sweep | IconEffect::Replace | IconEffect::Fill | IconEffect::Draw => {
                Self::REST
            }
        }
    }

    /// The short dip that stands for every effect under reduced motion.
    fn dip(t: f32) -> Self {
        Self {
            opacity: 1.0 - 0.5 * (PI * t).sin(),
            ..Self::REST
        }
    }

    fn mix(self, to: Self, t: f32) -> Self {
        let at = |a: f32, b: f32| a + (b - a) * t;
        Self {
            shift: at(self.shift, to.shift),
            scale: [
                at(self.scale[0], to.scale[0]),
                at(self.scale[1], to.scale[1]),
            ],
            rotation: at(self.rotation, to.rotation),
            opacity: at(self.opacity, to.opacity),
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// When the effect runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Play {
    /// Once, when the icon appears.
    Appear,
    /// Once per change of a value.
    Change,
    /// Over and over while a condition holds.
    While,
}

/// Seconds a run started over another one takes to leave the old pose.
const HANDOFF: f32 = 0.08;
/// Steps of an animated font axis: each one is a glyph in the atlas.
const FILL_STEPS: f32 = 8.0;

/// The outline of a path icon being drawn, kept between frames.
#[derive(Debug)]
struct Outline {
    data: String,
    measure: PathMeasure,
    scene: VectorHandle,
}

/// A component whose icons move (see the [module](self)).
///
/// By default the effect runs once, when the icon appears. Reduced motion
/// turns every effect into one short fade, and never repeats it.
#[derive(Debug)]
pub struct Md3IconMotion<W> {
    inner: W,
    effect: IconEffect,
    play: Play,
    watch: Option<Watch>,
    /// What the watched closure found: a change to play, or a condition.
    signal: Rc<Cell<bool>>,
    /// Seconds into the current run.
    clock: Option<f32>,
    /// How far [`IconEffect::Fill`] and [`IconEffect::Draw`] are, 0 to 1.
    level: f32,
    /// Pose a run started from, when it interrupted another.
    from: Pose,
    motion: MotionTokens,
    /// Icons of the last paint, and the ones being replaced.
    painted: RefCell<Vec<TextDrawCommand>>,
    leaving: Vec<TextDrawCommand>,
    outline: RefCell<Option<Outline>>,
}

impl<W: Widget> Md3IconMotion<W> {
    /// Runs `effect` once on the icons of `inner`, when it appears.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(inner: W, effect: IconEffect) -> Self {
        Self {
            inner,
            effect,
            play: Play::Appear,
            watch: None,
            signal: Rc::default(),
            clock: (effect != IconEffect::Replace).then_some(0.0),
            level: 0.0,
            from: Pose::REST,
            motion: MotionTokens::default(),
            painted: RefCell::default(),
            leaving: Vec::new(),
            outline: RefCell::default(),
        }
    }

    /// Runs the effect each time the value `read` returns changes, and not
    /// when the icon appears. Signals, props and computeds read inside are
    /// tracked.
    pub fn on_change<T: PartialEq + 'static>(mut self, read: impl Fn() -> T + 'static) -> Self {
        let (signal, last) = (Rc::new(Cell::new(false)), RefCell::new(None));
        let changed = signal.clone();
        self.signal = signal;
        self.play = Play::Change;
        self.clock = None;
        self.level = 1.0;
        self.watch(move || {
            let next = Some(read());
            let mut last = last.borrow_mut();
            if last.is_some() && *last != next {
                changed.set(true);
            }
            *last = next;
        })
    }

    /// Repeats the effect while `read` returns `true`; a run under way
    /// finishes, so the icon always comes to rest in place.
    /// [`IconEffect::Fill`] and [`IconEffect::Draw`] follow the condition
    /// instead: on while it holds, off when it does not.
    pub fn while_active(mut self, read: impl Fn() -> bool + 'static) -> Self {
        let signal = Rc::new(Cell::new(false));
        let on = signal.clone();
        self.signal = signal;
        self.play = Play::While;
        self = self.watch(move || on.set(read()));
        let on = self.signal.get();
        // It is in its state from the first frame: only changes animate.
        self.level = f32::from(on);
        self.clock = (on && !self.effect.is_state()).then_some(0.0);
        self
    }

    /// Repeats the effect for as long as the icon is there.
    pub fn repeating(self) -> Self {
        self.while_active(|| true)
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn watch(mut self, reads: impl Fn() + 'static) -> Self {
        let watch = Watch::new(reads);
        self.watch = Some(match self.inner.dirty_flags().cloned() {
            Some(flags) => watch.marking(flags, Dirty::TICK),
            None => watch,
        });
        self
    }

    /// The wrapped component.
    pub fn inner(&self) -> &W {
        &self.inner
    }

    /// The wrapped component, to change it.
    pub fn inner_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// `true` while the icon moves.
    pub fn is_running(&self) -> bool {
        self.clock.is_some()
    }

    /// Runs the effect now.
    pub fn run(&mut self) {
        self.from = self.pose();
        if self.motion.reduced && self.motion.reduced_policy == ReducedMotion::JumpToEnd {
            self.level = 1.0;
            self.clock = None;
            return;
        }
        if self.effect == IconEffect::Replace {
            self.leaving = self.painted.borrow().clone();
        }
        if self.effect.is_state() {
            self.level = 0.0;
        }
        self.clock = Some(0.0);
    }

    fn repeats(&self) -> bool {
        self.play == Play::While && self.signal.get() && !self.motion.reduced
    }

    /// Seconds of a run in this theme.
    fn duration(&self) -> f32 {
        let seconds = if self.motion.reduced {
            self.motion.reduced_fade() * if self.effect.is_state() { 1.0 } else { 2.0 }
        } else {
            self.effect.seconds() * self.motion.duration_scale()
        };
        if seconds.is_finite() {
            seconds.max(1e-3)
        } else {
            self.effect.seconds()
        }
    }

    /// How far the run is, 0 to 1.
    fn progress(&self) -> Option<f32> {
        Some((self.clock? / self.duration()).clamp(0.0, 1.0))
    }

    fn pose(&self) -> Pose {
        let Some(t) = self.progress() else {
            return Pose::REST;
        };
        let pose = match self.motion.reduced {
            true if !self.effect.is_state() && self.effect != IconEffect::Replace => Pose::dip(t),
            _ => Pose::at(self.effect, t, self.repeats()),
        };
        let blend = self.clock.unwrap_or(0.0) / HANDOFF;
        self.from.mix(pose, smooth(blend))
    }

    /// Takes what the watched closure found, then moves the clock.
    fn advance(&mut self, dt: f32) -> bool {
        let told = self.watch.as_ref().is_some_and(Watch::take);
        match self.play {
            Play::Change if told && self.signal.take() => self.run(),
            Play::While
                if told && self.clock.is_none() && !self.effect.is_state() && self.signal.get() =>
            {
                self.run();
            }
            _ => {}
        }
        if self.effect.is_state() {
            return self.follow(dt);
        }
        let Some(clock) = self.clock else {
            return false;
        };
        let (next, duration) = (clock + dt.max(0.0), self.duration());
        self.clock = if next < duration {
            Some(next)
        } else if self.repeats() {
            self.from = Pose::at(self.effect, 0.0, true);
            Some(next % duration)
        } else {
            None
        };
        if self.clock.is_none() {
            self.from = Pose::REST;
            self.leaving = Vec::new();
        }
        true
    }

    /// Moves the level of a lasting state towards where it belongs.
    fn follow(&mut self, dt: f32) -> bool {
        let target = match self.play {
            Play::While => f32::from(self.signal.get()),
            Play::Appear | Play::Change => 1.0,
        };
        if self.level == target {
            return self.clock.take().is_some();
        }
        let jump = self.motion.reduced && self.motion.reduced_policy == ReducedMotion::JumpToEnd;
        let step = if jump {
            1.0
        } else {
            dt.max(0.0) / self.duration()
        };
        self.level = if target > self.level {
            (self.level + step).min(target)
        } else {
            (self.level - step).max(target)
        };
        self.clock = Some(0.0);
        true
    }

    /// The outline of `icon` drawn up to `level`.
    fn drawn(&self, icon: &TextDrawCommand, level: f32) -> Option<PaintCommand> {
        let data = icon.vector_data()?;
        let mut kept = self.outline.borrow_mut();
        if kept.as_ref().is_none_or(|o| o.data != data) {
            *kept = Some(Outline {
                data: data.to_owned(),
                measure: PathMeasure::new(&Path2D::from_svg_data(data)?),
                scene: VectorScene::new(24.0, 24.0).into_handle(),
            });
        }
        let outline = kept.as_mut()?;
        let mut path = Path2D::new();
        PathTrim::new(0.0, smooth(level / 0.75)).write(&outline.measure, &mut path);
        let mut scene = VectorScene::next_of(outline.scene.scene(), 24.0, 24.0);
        // The line gives way to the filled icon.
        let mut color = icon.color;
        color[3] *= 1.0 - smooth((level - 0.7) / 0.3);
        let color = CanvasColor::from_argb(Argb::from_linear_f32_rgba(color).0);
        scene.push(VectorDraw::new(VectorItem::Stroke {
            path,
            style: StrokeStyle::new(1.25 * icon.size_pt as f32 / 24.0)
                .with_cap(LineCap::Round)
                .with_join(LineJoin::Round),
            paint: color.into(),
        }));
        outline.scene = scene.into_handle();
        outline
            .scene
            .paint_command(icon_box(icon), rect_of(icon.clip_bounds))
    }

    /// Paints one icon as the run has it now.
    fn paint_icon(&self, icon: &TextDrawCommand, out: &mut Vec<PaintCommand>) {
        let faded = |alpha: f32| {
            let mut icon = icon.clone();
            icon.color[3] *= alpha.clamp(0.0, 1.0);
            icon
        };
        match self.effect {
            IconEffect::Draw => {
                if self.motion.reduced || icon.material_symbol.is_some() {
                    return push(out, faded(self.level));
                }
                out.extend(self.drawn(icon, self.level));
                push(out, faded(smooth((self.level - 0.6) / 0.4)));
            }
            IconEffect::Sweep if !self.motion.reduced => {
                let t = self.progress().unwrap_or(1.0);
                // Dims, lights up from the bottom, and is whole again.
                let dim = 1.0 - 0.7 * (t / 0.12).min(1.0) * (1.0 - smooth((t - 0.85) / 0.15));
                push(out, faded(dim));
                let lit = smooth(t / 0.85);
                let side = icon.size_pt as f32;
                let mut bright = icon.clone();
                let band = LayoutRect::new(
                    icon.x,
                    icon.baseline_y + side * (1.0 - lit),
                    side,
                    side * lit,
                );
                let seen = rect_of(icon.clip_bounds).intersect(band);
                if !seen.is_empty() {
                    bright.clip_bounds = seen.to_array();
                    push(out, bright);
                }
            }
            IconEffect::Replace => {
                let t = self.progress().unwrap_or(1.0);
                let grown = smooth((t - 0.3) / 0.7);
                let scale = if self.motion.reduced {
                    1.0
                } else {
                    0.5 + 0.5 * grown
                };
                posed(
                    icon,
                    Pose {
                        scale: [scale; 2],
                        opacity: grown,
                        ..Pose::REST
                    },
                    out,
                );
            }
            _ => posed(icon, self.pose(), out),
        }
    }

    /// The icons that are giving way to the new ones.
    fn paint_leaving(&self, out: &mut Vec<PaintCommand>) {
        let t = smooth(self.progress().unwrap_or(1.0) / 0.6);
        for icon in &self.leaving {
            let scale = if self.motion.reduced {
                1.0
            } else {
                1.0 - 0.5 * t
            };
            let pose = Pose {
                scale: [scale; 2],
                opacity: 1.0 - t,
                ..Pose::REST
            };
            posed(icon, pose, out);
        }
    }
}

fn is_icon(command: &TextDrawCommand) -> bool {
    command.material_symbol.is_some() || command.vector_data().is_some()
}

fn rect_of([x, y, width, height]: [f32; 4]) -> LayoutRect {
    LayoutRect::new(x, y, width, height)
}

fn icon_box(icon: &TextDrawCommand) -> LayoutRect {
    let side = icon.size_pt as f32;
    LayoutRect::new(icon.x, icon.baseline_y, side, side)
}

fn push(out: &mut Vec<PaintCommand>, icon: TextDrawCommand) {
    if icon.color[3] > 0.0 {
        out.push(PaintCommand::Paint {
            primitives: Vec::new(),
            text: vec![icon],
        });
    }
}

/// Paints `icon` moved around its own center.
fn posed(icon: &TextDrawCommand, pose: Pose, out: &mut Vec<PaintCommand>) {
    if pose.opacity <= 0.0 {
        return;
    }
    let frame = icon_box(icon);
    let (cx, cy) = (frame.x + frame.width * 0.5, frame.y + frame.height * 0.5);
    let matrix = Affine2::scale(pose.scale[0], pose.scale[1])
        .then(Affine2::rotation(pose.rotation))
        .around(cx, cy)
        .then(Affine2::translation(0.0, pose.shift * frame.height));
    let clip = rect_of(icon.clip_bounds);
    let mut icon = icon.clone();
    // The clip of the view stays still while the icon moves under it.
    icon.clip_bounds = LayoutRect::new(
        frame.x - frame.width,
        frame.y - frame.height,
        frame.width * 3.0,
        frame.height * 3.0,
    )
    .to_array();
    out.push(PaintCommand::Transform {
        matrix,
        clip,
        opacity: pose.opacity.min(1.0),
        commands: vec![PaintCommand::Paint {
            primitives: Vec::new(),
            text: vec![icon],
        }],
    });
}

impl<W: Widget + 'static> Widget for Md3IconMotion<W> {
    iron_engine_core::delegate_widget! {
        inner;
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
        fn retains_paint(&self) -> bool {
            self.inner.retains_paint()
        }
        fn paint_subtree_cacheable(&self) -> bool {
            self.inner.paint_subtree_cacheable()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.motion = ctx.motion;
            self.inner.laid_out(engine, ctx)
        }
        fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
            if let Some(watch) = &self.watch {
                watch.set_wake(wakeup.clone());
            }
            self.inner.set_wakeup_notifier(wakeup);
        }
        fn tick_idle(&self) -> bool {
            self.clock.is_none()
                && !self.watch.as_ref().is_some_and(Watch::is_pending)
                && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let inner = tick_child(&mut self.inner, dt);
            let moved = self.advance(dt);
            if moved {
                self.inner.mark_dirty(Dirty::PAINT);
            }
            inner || moved
        }
        fn requires_ordered_paint(&self) -> bool {
            (self.clock.is_some() && self.effect != IconEffect::Fill)
                || self.inner.requires_ordered_paint()
        }
        fn render_text(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<TextDrawCommand>,
        ) {
            let first = out.len();
            self.inner.render_text(rect, clip, theme, out);
            match self.effect {
                IconEffect::Fill => {
                    let fill = (smooth(self.level) * FILL_STEPS).round() / FILL_STEPS;
                    for icon in out.iter_mut().skip(first) {
                        if icon.material_symbol.is_some() {
                            let axes = icon.effects.variations;
                            icon.effects.variations = axes.set(b"FILL", fill);
                        }
                    }
                }
                // Undrawn and at rest: nothing to show.
                IconEffect::Draw if self.level <= 0.0 && self.clock.is_none() => {
                    let mut at = 0;
                    out.retain(|command| {
                        at += 1;
                        at <= first || !is_icon(command)
                    });
                }
                IconEffect::Replace => {
                    let mut painted = self.painted.borrow_mut();
                    painted.clear();
                    painted.extend(out.iter().skip(first).filter(|c| is_icon(c)).cloned());
                }
                _ => {}
            }
        }
        fn ordered_paint(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            primitives: &[GpuPrimitiveInstance],
            text: &[TextDrawCommand],
            overlay: bool,
            out: &mut Vec<PaintCommand>,
        ) {
            if overlay || self.clock.is_none() || self.effect == IconEffect::Fill {
                return self
                    .inner
                    .ordered_paint(rect, clip, theme, primitives, text, overlay, out);
            }
            let (icons, words): (Vec<_>, Vec<_>) = text.iter().cloned().partition(is_icon);
            self.inner
                .ordered_paint(rect, clip, theme, primitives, &words, overlay, out);
            self.paint_leaving(out);
            for icon in &icons {
                self.paint_icon(icon, out);
            }
        }
    }
}
