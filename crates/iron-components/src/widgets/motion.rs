//! Normalized motion state, a reusable player and library-rendered motion surfaces.
use crate::prelude::*;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::{
    core::accessibility::{AccessibilityRole, AccessibleNode},
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    locale::{fill, Locale, UiStrings},
};
pub use md3_design::motion::SpringPreset;
use md3_design::motion::{
    CarouselEngine, CubicBezier, Ease, ReducedMotion, RippleState, SpringSolver,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Kind of motion.
pub enum MotionKind {
    /// Spring-based motion.
    Spring,
    /// Easing-curve motion.
    Curve,
    /// Ripple motion.
    Ripple,
    /// Shape morph motion.
    Morph,
    /// Carousel motion.
    Carousel,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Easing curve used by curve-based motion.
pub enum MotionCurve {
    /// Emphasized easing.
    Emphasized,
    /// Emphasized deceleration easing.
    EmphasizedDecelerate,
    /// Emphasized acceleration easing.
    EmphasizedAccelerate,
    /// Standard easing.
    Standard,
    /// Standard deceleration easing.
    StandardDecelerate,
    /// Standard acceleration easing.
    StandardAccelerate,
    /// A curve of your own; see [`CustomCurve`].
    Custom(CustomCurve),
}
/// A curve of your own for [`MotionCurve::Custom`]. [`MotionSettings`] is `Copy`,
/// so the curve lives for the rest of the program: build each one once, at
/// startup, and copy the handle. Two handles are equal when they are the same
/// handle, not when their curves look alike.
#[derive(Debug, Clone, Copy)]
pub struct CustomCurve(&'static Ease);
impl CustomCurve {
    /// Keeps `ease` for the rest of the program and returns its handle.
    pub fn new(ease: Ease) -> Self {
        Self(Box::leak(Box::new(ease)))
    }
    /// The curve behind this handle.
    pub fn ease(self) -> &'static Ease {
        self.0
    }
}
impl PartialEq for CustomCurve {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}
impl Eq for CustomCurve {}
impl MotionCurve {
    /// Evaluates the curve at normalized time `t`.
    pub fn evaluate(self, t: f32) -> f32 {
        let curve = match self {
            Self::Custom(custom) => {
                return custom.ease().sample(t);
            }
            Self::Emphasized => CubicBezier::emphasized(),
            Self::EmphasizedDecelerate => CubicBezier::emphasized_decelerate(),
            Self::EmphasizedAccelerate => CubicBezier::emphasized_accelerate(),
            Self::Standard => CubicBezier::standard(),
            Self::StandardDecelerate => CubicBezier::standard_decelerate(),
            Self::StandardAccelerate => CubicBezier::standard_accelerate(),
        };
        curve.evaluate(if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
/// Snapshot of a motion controller's settings.
pub struct MotionSettings {
    /// Springs are the default for visual transitions. set_curve opts out.
    pub use_spring: bool,
    /// Whether the motion is playing.
    pub playing: bool,
    /// Target value, from 0.0 to 1.0.
    pub target: f32,
    /// Duration in seconds.
    pub duration: f32,
    /// Playback speed multiplier.
    pub speed: f32,
    /// Whether reduced motion is requested.
    pub reduced_motion: bool,
    /// Spring preset used by spring motion.
    pub spring: SpringPreset,
    /// Easing curve used by curve motion.
    pub curve: MotionCurve,
    /// What the player does under reduced motion. `None` follows what
    /// the host published from the theme (a short fade by default).
    pub reduced_policy: Option<ReducedMotion>,
}
impl Default for MotionSettings {
    fn default() -> Self {
        Self {
            use_spring: true,
            playing: true,
            target: 0.0,
            duration: 1.5,
            speed: 1.0,
            reduced_motion: false,
            spring: SpringPreset::FastSpatial,
            curve: MotionCurve::Emphasized,
            reduced_policy: None,
        }
    }
}
impl MotionSettings {
    /// The reduced-motion behavior in force: the controller's own choice, or
    /// the one the host published from the theme.
    pub fn effective_reduced_policy(&self) -> ReducedMotion {
        self.reduced_policy
            .unwrap_or_else(iron_engine_core::core::animation::reduced_motion_policy)
    }
}
/// UI-thread configuration. Clones share commands, not a consumable command queue:
/// several players can observe the same target without stealing each other's update.
#[derive(Debug, Clone)]
pub struct MotionController(
    Rc<Cell<MotionSettings>>,
    pub(crate) iron_engine_core::core::graph::Signal<()>,
);
impl Default for MotionController {
    fn default() -> Self {
        Self(
            Rc::new(Cell::new(MotionSettings::default())),
            iron_engine_core::core::graph::Signal::new(()),
        )
    }
}
impl MotionController {
    /// Subscribes to settings changes; returns a disposable subscription.
    pub fn subscribe_disposable(
        &self,
        callback: impl Fn() + 'static,
    ) -> iron_engine_core::core::reactive::DisposableSubscription {
        self.1.subscribe_disposable(callback)
    }
    /// Number of active subscribers.
    pub fn subscriber_count(&self) -> usize {
        self.1.listener_count()
    }
    /// Current settings snapshot.
    pub fn settings(&self) -> MotionSettings {
        self.0.get()
    }
    fn update(&self, f: impl FnOnce(&mut MotionSettings)) {
        let previous = self.settings();
        let mut s = previous;
        f(&mut s);
        if s != previous {
            self.0.set(s);
            self.1.set(());
        }
    }
    /// Sets the target, clamped to 0.0..=1.0; non-finite values are ignored.
    pub fn set_target(&self, target: f32) {
        if target.is_finite() {
            self.update(|s| s.target = target.clamp(0.0, 1.0));
        }
    }
    /// Reverses the motion toward the opposite target.
    pub fn reverse(&self) {
        self.set_target(1.0 - self.settings().target);
    }
    /// Starts or pauses playback.
    pub fn set_playing(&self, playing: bool) {
        self.update(|s| s.playing = playing);
    }
    /// Finite durations in 1ms..=60s; invalid values leave configuration unchanged.
    pub fn set_duration(&self, seconds: f32) {
        if seconds.is_finite() && seconds > 0.0 {
            self.update(|s| s.duration = seconds.clamp(0.001, 60.0));
        }
    }
    /// Finite speeds in 0.01..=16; pause uses set_playing(false).
    pub fn set_speed(&self, speed: f32) {
        if speed.is_finite() && speed > 0.0 {
            self.update(|s| s.speed = speed.clamp(0.01, 16.0));
        }
    }
    /// Sets whether reduced motion is requested.
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.update(|s| s.reduced_motion = reduced);
    }
    /// Pins what the player does under reduced motion (a short fade or
    /// a jump), instead of following what the host published from the theme.
    pub fn set_reduced_motion_policy(&self, policy: ReducedMotion) {
        self.update(|s| s.reduced_policy = Some(policy));
    }
    /// Sets the spring preset.
    pub fn set_spring(&self, preset: SpringPreset) {
        self.update(|s| {
            s.spring = preset;
            s.use_spring = true;
        });
    }
    /// Sets the easing curve.
    pub fn set_curve(&self, curve: MotionCurve) {
        self.update(|s| {
            s.curve = curve;
            s.use_spring = false;
        });
    }
}
/// A normalized scalar player usable without any gallery or renderer.
/// Retargeting preserves position (and spring velocity); settings are applied even
/// at dt=0. Positive elapsed time is capped to 60s before numerical integration.
#[derive(Debug)]
pub struct MotionPlayer {
    pub(crate) system_reduced_motion: bool,
    controller: MotionController,
    kind: MotionKind,
    solver: SpringSolver,
    observed: MotionSettings,
    /// Motion of the theme, which gives each preset its spring.
    motion: md3_design::MotionTokens,
    value: f32,
    origin: f32,
    elapsed: f32,
    /// Reduced-motion fade in progress: (value it started from, seconds elapsed).
    fade: Option<(f32, f32)>,
}
impl MotionPlayer {
    pub(crate) fn changes(&self) -> &iron_engine_core::core::graph::Signal<()> {
        &self.controller.1
    }
    /// Creates a player for `kind` driven by `controller`.
    pub fn new(kind: MotionKind, controller: MotionController) -> Self {
        let observed = MotionSettings::default();
        Self {
            system_reduced_motion: false,
            controller,
            kind,
            solver: SpringSolver::new(0.0, observed.spring),
            observed,
            motion: md3_design::MotionTokens::default(),
            value: 0.0,
            origin: 0.0,
            elapsed: observed.duration,
            fade: None,
        }
    }
    /// The controller's settings are the ones the last `tick` observed.
    pub(crate) fn is_synced(&self) -> bool {
        self.controller.settings() == self.observed
    }
    /// Current value.
    pub fn value(&self) -> f32 {
        self.value
    }
    /// Current velocity (spring motion).
    pub fn velocity(&self) -> f32 {
        self.solver.velocity
    }
    /// Current target.
    pub fn target(&self) -> f32 {
        self.controller.settings().target
    }
    /// Takes the motion of the theme: each spring preset gets the spring it
    /// has there (the motion scheme and the springs the theme tuned).
    pub fn set_motion(&mut self, motion: &md3_design::MotionTokens) {
        self.motion = *motion;
    }
    /// Advances the animation by `dt` seconds; returns `true` while it is still changing.
    pub fn tick(&mut self, dt: f32) -> bool {
        let s = self.controller.settings();
        let changed = s != self.observed;
        let retarget = s.target != self.observed.target;
        let timing = s.duration != self.observed.duration
            || s.curve != self.observed.curve
            || s.use_spring != self.observed.use_spring;
        if retarget || timing {
            self.origin = self.value;
            self.elapsed = if self.value == s.target {
                s.duration
            } else {
                0.0
            };
            self.solver.set_target(s.target);
        }
        let (k, z) = self.motion.spring(s.spring);
        self.solver.stiffness = k;
        self.solver.damping_ratio = z;
        self.observed = s;
        if s.reduced_motion || self.system_reduced_motion {
            let moving = self.reduce(&s, dt, retarget);
            return changed || moving;
        }
        self.fade = None;
        if !s.playing || !dt.is_finite() || dt <= 0.0 || self.kind == MotionKind::Ripple {
            return changed;
        }
        let dt = (dt as f64 * s.speed as f64).min(60.0) as f32;
        let before = self.value;
        let active = if self.kind == MotionKind::Spring
            || (self.kind != MotionKind::Curve && s.use_spring)
        {
            let active = self.solver.step(dt);
            self.value = self.solver.position;
            active
        } else if self.elapsed < s.duration {
            self.elapsed = (self.elapsed + dt).min(s.duration);
            self.value = if self.elapsed >= s.duration {
                s.target
            } else {
                self.origin + (s.target - self.origin) * s.curve.evaluate(self.elapsed / s.duration)
            };
            if md3_design::motion::trace::enabled() {
                md3_design::motion::trace::record(
                    md3_design::motion::trace::key_of(self),
                    md3_design::motion::trace::StepKind::Tween,
                    dt,
                    before,
                    self.value,
                    s.target,
                    0.0,
                    self.elapsed < s.duration,
                    s.duration,
                    self.elapsed / s.duration,
                );
            }
            self.elapsed < s.duration
        } else {
            false
        };
        if self.kind != MotionKind::Spring && (self.kind == MotionKind::Curve || !s.use_spring) {
            self.solver.position = self.value;
            self.solver.velocity = (self.value - before) / dt;
        }
        changed || active || self.value != before
    }
    /// One tick under reduced motion. `JumpToEnd` (and a ripple, which
    /// has nothing to fade to) lands on the target now; `ShortFade` moves there
    /// linearly over `REDUCED_MOTION_FADE` seconds, from where the value is,
    /// restarting on a retarget. `true` while the value changed or another
    /// frame is needed; `false` at rest.
    fn reduce(&mut self, s: &MotionSettings, dt: f32, retarget: bool) -> bool {
        let before = self.value;
        let had_velocity = self.solver.velocity != 0.0;
        self.solver.velocity = 0.0;
        let jump = s.effective_reduced_policy() == ReducedMotion::JumpToEnd
            || self.kind == MotionKind::Ripple;
        if jump || (self.value == s.target && self.fade.is_none()) {
            self.fade = None;
            self.value = s.target;
            self.solver.position = s.target;
            self.elapsed = s.duration;
            return had_velocity || self.value != before;
        }
        let mut fade = match self.fade {
            Some(fade) if !retarget => fade,
            _ => (self.value, 0.0),
        };
        if dt.is_finite() && dt > 0.0 {
            fade.1 += dt;
        }
        let progress = (fade.1 / md3_design::motion::REDUCED_MOTION_FADE).clamp(0.0, 1.0);
        let done = progress >= 1.0;
        self.value = if done {
            s.target
        } else {
            fade.0 + (s.target - fade.0) * progress
        };
        self.solver.position = self.value;
        self.fade = (!done).then_some(fade);
        if done {
            self.elapsed = s.duration;
        }
        !done || self.value != before || had_velocity
    }
}

/// Reusable motion surface. Controllers/players contain timing; this widget owns
/// paint, ripple input and adaptive geometry. No demo action buttons are imposed.
#[derive(Debug)]
pub struct Md3MotionView {
    wake_binding: iron_engine_core::core::reactive::WidgetWakeBinding,
    id: WidgetId,
    kind: MotionKind,
    controller: MotionController,
    player: MotionPlayer,
    /// The press of the ripple kind: the ripple of the kit, so the theme's
    /// press effect (wave, highlight, none, custom) applies here too.
    ripple: iron_controls::widget_kit::ripple::Ripple,
    focused: bool,
    /// Layout style of the motion view.
    pub style: FlexDivStyle,
    morph_path: Arc<str>,
    morph_step: u16,
    strings: &'static UiStrings,
    /// Retained layout (a single node; value, ripple and focus are paint).
    retained: Retained,
    /// `style` of the last layout (public field, changed without a mark).
    laid_style: Option<FlexDivStyle>,
    /// The last `tick` reported the player or the ripple still moving.
    animating: bool,
}
impl Md3MotionView {
    /// Creates a motion view for `kind` driven by `controller`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(kind: MotionKind, controller: MotionController) -> Self {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(180.0));
        style.flex_shrink = 0.0;
        Self {
            wake_binding: Default::default(),
            id: WidgetId::next(),
            kind,
            player: MotionPlayer::new(kind, controller.clone()),
            controller,
            ripple: Default::default(),
            focused: false,
            style,
            morph_path: Arc::from(""),
            morph_step: 0,
            strings: UiStrings::of(Locale::default()),
            retained: Retained::new(),
            laid_style: None,
            animating: false,
        }
    }
    /// Current value.
    pub fn value(&self) -> f32 {
        self.player.value()
    }
    /// Current target.
    pub fn target(&self) -> f32 {
        self.player.target()
    }
    /// Current ripple state.
    pub fn ripple_state(&self) -> RippleState {
        self.ripple.state()
    }
    /// Textual status of the motion.
    pub fn status(&self) -> String {
        self.status_in(self.strings)
    }
    fn status_in(&self, strings: &UiStrings) -> String {
        let s = self.controller.settings();
        let state = if s.playing {
            strings.running
        } else {
            strings.paused
        };
        let reduced = if s.reduced_motion || self.player.system_reduced_motion {
            strings.motion_reduced_motion
        } else {
            ""
        };
        if self.kind == MotionKind::Ripple {
            fill(strings.motion_ripple_status_template, &[state, reduced])
        } else {
            fill(
                strings.motion_status_template,
                &[
                    &format!("{:.3}", self.value()),
                    &format!("{:.2}", s.target),
                    state,
                    &format!("{:.2}", s.speed),
                    &format!("{:.1}", s.duration),
                    reduced,
                ],
            )
        }
    }
    fn sync_morph(&mut self) {
        let step = (self.value().clamp(0.0, 1.0) * 256.0).round() as u16;
        if step != self.morph_step {
            self.morph_step = step;
            self.morph_path = Arc::from(
                md3_design::motion::MorphPathEngine::checkbox_check_outline_path(
                    step as f32 / 256.0,
                    1.5,
                ),
            );
        }
    }
    /// Advances the player, the morph path and the ripple; `true` while anything moves.
    fn advance(&mut self, dt: f32) -> bool {
        let changed = self.player.tick(dt);
        if self.kind == MotionKind::Morph {
            self.sync_morph();
        }
        let s = self.controller.settings();
        if s.reduced_motion || self.player.system_reduced_motion {
            let showing = self.ripple.clear();
            return changed || showing;
        }
        if self.kind != MotionKind::Ripple || !s.playing || !dt.is_finite() || dt <= 0.0 {
            return changed;
        }
        // Holding needs no continuous frames; release itself requests the next frame.
        let wave = self
            .ripple
            .tick((dt as f64 * s.speed as f64).min(60.0) as f32);
        changed || wave.repaint
    }
}
impl Widget for Md3MotionView {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.laid_style.as_ref() == Some(&self.style)
    }
    /// The controller is shared state that changes without a mark: idle only while the
    /// player has seen its current settings and nothing is moving.
    fn tick_idle(&self) -> bool {
        !self.animating
            && !self.retained.flags().needs_tick()
            && self.controller.settings() == self.player.observed
    }
    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake_binding.bind(&self.controller.1, wake);
    }

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        self.kind == MotionKind::Ripple
    }
    fn is_hit_testable(&self) -> bool {
        self.kind == MotionKind::Ripple
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        self.strings = c.strings();
        self.player.set_motion(&c.motion);
        if self
            .ripple
            .sync(c, &md3_design::app_style::StyleOverride::NONE)
        {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = e.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        if self.tick(0.0) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let style = self.style.clone();
        if let Some(node) = self.retained.recall(e, c, &style, 0) {
            return node;
        }
        let start = e.slot_cursor();
        let node = e
            .create_flex_node(&style, c)
            .unwrap_or_else(|_| e.fallback_leaf_node());
        self.laid_style = Some(style.clone());
        self.retained.record(e, start, node, c, &style, 0)
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.player.system_reduced_motion != reduced {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.player.system_reduced_motion = reduced;
    }
    fn tick(&mut self, dt: f32) -> bool {
        let active = self.advance(dt);
        self.animating = active;
        active
    }
    fn handle_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        if self.kind != MotionKind::Ripple {
            return EventResponse::Ignored;
        }
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        match e.kind {
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            DomEventKind::Blur | DomEventKind::PointerCancel => {
                self.focused = self.focused && !matches!(e.kind, DomEventKind::Blur);
                self.ripple.clear();
                return EventResponse::Handled;
            }
            _ => {}
        }
        let s = self.controller.settings();
        if s.reduced_motion || self.player.system_reduced_motion {
            return EventResponse::Ignored;
        }
        match e.kind {
            DomEventKind::PointerDown { .. }
                if s.playing && r.contains_point(e.client_x, e.client_y) =>
            {
                self.ripple.press(e.client_x, e.client_y, r);
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } => {
                self.ripple.release();
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::Enter | vk::Space,
                ..
            } if s.playing => {
                // A held key presses once; the repeats are taken.
                if !iron_engine_core::js::events::key_is_repeat() {
                    self.ripple
                        .press(r.x + r.width * 0.5, r.y + r.height * 0.5, r);
                    self.ripple.release();
                }
                EventResponse::Consumed
            }
            DomEventKind::KeyUp {
                key_code: vk::Enter | vk::Space,
            } => {
                self.ripple.release();
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let clip = c.intersect(r).to_array();
        out.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: clip,
            bg_color: t.scheme().surface_container.to_linear_f32_rgba(),
            corner_radii: iron_controls::widget_kit::style::corners(
                t,
                md3_design::tokens::CornerRole::Large,
                0.0,
            ),
            border_color: if self.focused {
                t.scheme().primary.to_linear_f32_rgba()
            } else {
                [0.0; 4]
            },
            notch_data: if self.focused {
                [0.0, 0.0, 2.0, 0.0]
            } else {
                [0.0; 4]
            },
            ..Default::default()
        });
        let mut shape = |bounds, radius| {
            out.push(GpuPrimitiveInstance {
                bounds,
                clip_bounds: clip,
                corner_radii: [radius; 4],
                bg_color: t.scheme().primary.to_linear_f32_rgba(),
                ..Default::default()
            })
        };
        match self.kind {
            MotionKind::Spring | MotionKind::Curve => {
                let size = 40.0f32.min(r.width.max(0.0)).min(r.height.max(0.0));
                let travel = (r.width - size - 32.0).max(0.0);
                let pad = ((r.width - size) * 0.5).clamp(0.0, 16.0);
                shape(
                    [
                        r.x + pad + self.value().clamp(0.0, 1.0) * travel,
                        r.y + (r.height - size) * 0.5,
                        size,
                        size,
                    ],
                    size * 0.5,
                );
            }
            MotionKind::Carousel if r.width > 0.0 => {
                let base = 160.0f32.min(r.width);
                let offset =
                    self.value().clamp(0.0, 1.0) * (7.0 * (base + 12.0) - r.width).max(0.0);
                for i in 0..7 {
                    let k = CarouselEngine::calculate_keylines(r.width, i, offset, base, 12.0);
                    if k.position_x + k.width >= 0.0 && k.position_x < r.width {
                        shape(
                            [
                                r.x + k.position_x,
                                r.y + 16.0,
                                k.width,
                                (r.height - 32.0).max(0.0),
                            ],
                            k.corner_radius,
                        );
                    }
                }
            }
            MotionKind::Ripple => {
                let mut surface = GpuPrimitiveInstance {
                    bounds: r.to_array(),
                    clip_bounds: clip,
                    corner_radii: iron_controls::widget_kit::style::corners(
                        t,
                        md3_design::tokens::CornerRole::Large,
                        0.0,
                    ),
                    bg_color: t.scheme().primary_container.to_linear_f32_rgba(),
                    ..Default::default()
                };
                // The press goes through the kit, in the primary color.
                let press = self.ripple.paint(t, &mut surface, r, t.scheme().primary);
                out.push(surface);
                out.extend(press);
            }
            _ => {}
        }
    }
    fn render_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.kind == MotionKind::Morph && !self.morph_path.is_empty() {
            let size = (r.width.min(r.height) - 24.0).clamp(0.0, 144.0) as u32;
            if size > 0 {
                out.push(TextDrawCommand::vector_path(
                    self.morph_path.clone(),
                    r.x + (r.width - size as f32) * 0.5,
                    r.y + (r.height - size as f32) * 0.5,
                    size,
                    t.scheme().primary.to_linear_f32_rgba(),
                    c.intersect(r).to_array(),
                ));
            }
        }
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(
                self.id,
                if self.is_focusable() {
                    AccessibilityRole::Button
                } else {
                    AccessibilityRole::Group
                },
                r,
            )
            .with_label(format!("{:?}", self.kind))
            .with_value(self.status_in(self.strings))
            .with_focusable(self.is_focusable())
            .with_focused(self.focused),
        )
    }
}

#[cfg(test)]
mod custom_curve_tests {
    use super::*;

    #[test]
    fn a_custom_curve_drives_the_controller_and_keeps_settings_copy() {
        let curve = CustomCurve::new(Ease::quad_in());
        assert_eq!(MotionCurve::Custom(curve).evaluate(0.5), 0.25);
        assert_eq!(MotionCurve::Custom(curve), MotionCurve::Custom(curve));
        assert_ne!(
            MotionCurve::Custom(curve),
            MotionCurve::Custom(CustomCurve::new(Ease::quad_in()))
        );
        let controller = MotionController::default();
        controller.set_curve(MotionCurve::Custom(curve));
        let settings: MotionSettings = controller.settings();
        assert_eq!(settings.curve, MotionCurve::Custom(curve));
    }
}

#[cfg(test)]
mod press_effect_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use iron_controls::widget_kit::ripple::{register_press_effect, PressEffectFrame};
    use md3_design::tokens::{PressEffect, RipplePatch};
    use md3_design::ThemeOverride;

    const R: LayoutRect = LayoutRect {
        x: 100.0,
        y: 200.0,
        width: 400.0,
        height: 180.0,
    };

    /// A ripple view laid out under `theme`, pressed at (130, 240) and
    /// advanced 50 ms; what it paints.
    fn pressed(theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
        let mut view = Md3MotionView::new(MotionKind::Ripple, MotionController::default());
        let ctx = CssContext::new(800.0, 600.0)
            .with_effects(theme.interaction_effects())
            .with_motion(theme.motion());
        view.layout(&mut LayoutEngine::new(), &ctx);
        view.handle_event(&DomEvent::pointer_down(130.0, 240.0, 0), R);
        view.tick(0.05);
        let mut out = Vec::new();
        view.render(R, R, theme, &mut out);
        out
    }

    #[test]
    fn the_motion_view_press_goes_through_the_kit_ripple() {
        // The wave: tinted with the primary color, from the press point.
        let theme = ThemeManager::default();
        let wave = pressed(&theme);
        let painted: Vec<_> = wave.iter().filter(|p| p.ripple_tinted()).collect();
        assert_eq!(painted.len(), 1);
        let [r, g, b, _] = theme.scheme().primary.to_linear_f32_rgba();
        assert_eq!(painted[0].state_color, [r, g, b, 0.0]);
        assert_eq!(
            (painted[0].ripple_data[0], painted[0].ripple_data[1]),
            (130.0, 240.0)
        );

        // The press effect of a scope reaches it: no press at all...
        let none = theme
            .derive(&ThemeOverride::new().with_ripple(RipplePatch::NONE.effect(PressEffect::None)));
        assert!(pressed(&none).iter().all(|p| p.ripple_data == [0.0; 4]));

        // ...a flat highlight centred on the view...
        let flat = theme.derive(
            &ThemeOverride::new().with_ripple(RipplePatch::NONE.effect(PressEffect::Highlight)),
        );
        let highlight = pressed(&flat);
        let lit = highlight
            .iter()
            .find(|p| p.ripple_tinted())
            .expect("highlight");
        assert_eq!((lit.ripple_data[0], lit.ripple_data[1]), (300.0, 290.0));
        assert!(
            lit.ripple_data[2] > 1000.0 * R.width * 0.5,
            "far past the corners"
        );

        // ...and a registered painter, with the press frame.
        let seen = Rc::new(Cell::new(None));
        let log = Rc::clone(&seen);
        let id = register_press_effect(Rc::new(
            move |frame: &PressEffectFrame<'_>, out: &mut Vec<GpuPrimitiveInstance>| {
                log.set(Some((frame.point, frame.rect)));
                out.push(GpuPrimitiveInstance {
                    bounds: frame.rect.to_array(),
                    bg_color: frame.color,
                    ..Default::default()
                });
            },
        ));
        let custom = theme.derive(
            &ThemeOverride::new().with_ripple(RipplePatch::NONE.effect(PressEffect::Custom(id))),
        );
        let painted = pressed(&custom);
        assert_eq!(seen.get(), Some(([130.0, 240.0], R)));
        assert!(painted.iter().all(|p| !p.ripple_tinted()));
        assert_eq!(painted.last().map(|p| p.bounds), Some(R.to_array()));
    }
}
