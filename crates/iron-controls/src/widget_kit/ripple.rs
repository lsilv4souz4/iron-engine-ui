//! The press ripple of every pressable control.
//!
//! One [`Ripple`] per control: it reads the ripple of the theme and of the
//! instance in `layout` ([`Ripple::sync`]), follows the press in the event
//! handler ([`Ripple::track`]), advances in `tick` and writes the wave into
//! the control's own primitive in `render` ([`Ripple::paint`]). A control
//! whose state lives in a [`StateLayer`](super::state_layer::StateLayer)
//! gets the same ripple from it.
//!
//! With the ripple off (theme, `ThemeScope`, instance, or reduced motion) a
//! press starts nothing: no frame is asked for and no primitive changes.
//!
//! What a press draws is the [`PressEffect`] of the ripple in force: the
//! wave, a flat highlight, nothing, or a painter registered with
//! [`register_press_effect`]. One function decides it for
//! every control and every paint path (`write_wave`), so a change of effect
//! in the theme, a `ThemeScope` or an instance reaches every component.

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::StyleOverride;
use md3_design::color::Argb;
use md3_design::motion::{RipplePhase, RippleState};
use md3_design::tokens::{PressEffect, PressEffectId, RippleStyle};

use super::expressive_support::{activation_key, ActivationKey};

/// What [`Ripple::tick`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RippleFrame {
    /// The wave still grows or fades: another frame is needed.
    pub more: bool,
    /// The wave moved in this tick (or took its last step): repaint.
    pub repaint: bool,
}

/// The press ripple of one control.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ripple {
    wave: RippleState,
    /// The ripple in force: the theme's with the instance's changes on top,
    /// its durations already multiplied by the duration scale of the theme.
    style: RippleStyle,
    reduced: bool,
    /// The wave came from the keyboard: it fades by itself once grown.
    tap: bool,
}

impl Ripple {
    /// Call from `layout`: adopts the ripple of the theme of `ctx` with the
    /// changes of the instance (`local.ripple`) on top. Returns `true` when
    /// a wave that was showing has to go (the ripple was turned off), so the
    /// caller repaints.
    #[inline]
    pub fn sync(&mut self, ctx: &CssContext, local: &StyleOverride) -> bool {
        let style = local
            .ripple
            .over(ctx.effects.ripple)
            .scaled(ctx.motion.duration_scale());
        if style == self.style {
            return false;
        }
        self.style = style;
        !style.is_visible() && self.clear()
    }

    /// The ripple in force (after [`Self::sync`]).
    pub fn style(&self) -> RippleStyle {
        self.style
    }

    /// Under reduced motion a press starts no wave ([`PressEffect::Ripple`]),
    /// and a wave in progress goes at once. A highlight and a custom effect
    /// still show, with no animation: full at the press, gone at the release.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        if reduced {
            self.clear();
        }
    }

    /// Removes the wave. `true` when one was showing.
    pub fn clear(&mut self) -> bool {
        let showing = self.is_showing();
        self.wave = RippleState::default();
        self.tap = false;
        showing
    }

    /// Whether a press starts a wave now.
    pub fn is_enabled(&self) -> bool {
        self.style.is_visible() && !(self.reduced && self.style.effect == PressEffect::Ripple)
    }

    /// Starts a wave at (`x`, `y`), a point of the window, on a control at
    /// `rect`. `true` when a wave started (the caller asks for frames).
    pub fn press(&mut self, x: f32, y: f32, rect: LayoutRect) -> bool {
        if !self.is_enabled() {
            return false;
        }
        self.tap = false;
        let style = if self.reduced {
            // No motion: the effect shows at once and goes at the release.
            self.style.with_durations(0.0, 0.0)
        } else {
            self.style
        };
        self.wave
            .start_press_with(x - rect.x, y - rect.y, rect.width, rect.height, &style);
        true
    }

    /// A whole press from the centre of `rect`, for an activation by the
    /// keyboard: the wave grows and fades by itself.
    pub fn tap(&mut self, rect: LayoutRect) -> bool {
        let started = self.press(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5, rect);
        self.tap = started;
        started
    }

    /// The press ended: the wave fades.
    pub fn release(&mut self) {
        self.tap = false;
        self.wave.release();
    }

    /// Follows `event` on a control at `rect`: a press inside starts the wave
    /// where the pointer is, Enter or Space start it at the centre, and the
    /// release, a cancelled pointer and the loss of focus let it fade. Does
    /// not answer the event. `true` when a wave started or began to fade, so
    /// the caller asks for frames (`Dirty::TICK | Dirty::PAINT`).
    #[inline]
    pub fn track(&mut self, event: &DomEvent, rect: LayoutRect, disabled: bool) -> bool {
        match event.kind {
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel | DomEventKind::Blur => {
                self.end()
            }
            _ if disabled => false,
            DomEventKind::PointerDown { .. }
                if rect.contains_point(event.client_x, event.client_y) =>
            {
                self.press(event.client_x, event.client_y, rect)
            }
            DomEventKind::KeyDown { .. } if activation_key(event) == ActivationKey::Press => {
                self.tap(rect)
            }
            _ => false,
        }
    }

    /// Releases a wave in progress; `true` when there was one.
    fn end(&mut self) -> bool {
        let live = matches!(
            self.wave.phase,
            RipplePhase::Expanding | RipplePhase::Holding
        );
        self.tap = false;
        self.wave.release();
        live
    }

    /// Advances the wave by `dt` seconds.
    #[inline]
    pub fn tick(&mut self, dt: f32) -> RippleFrame {
        if self.wave.phase == RipplePhase::Idle {
            return RippleFrame::default();
        }
        let moving = matches!(
            self.wave.phase,
            RipplePhase::Expanding | RipplePhase::Fading
        );
        // A long frame does not skip the wave: at most one second per step.
        let mut more = self
            .wave
            .update(if dt.is_finite() { dt.min(1.0) } else { dt });
        if self.tap && self.wave.phase == RipplePhase::Holding {
            // A wave of the keyboard has no release to wait for.
            self.tap = false;
            self.wave.release();
            more = true;
        }
        RippleFrame {
            more,
            repaint: moving || more,
        }
    }

    /// Whether `tick` would change nothing now: no wave, or a wave fully
    /// grown that waits for the release.
    #[inline]
    pub fn is_idle(&self) -> bool {
        matches!(self.wave.phase, RipplePhase::Idle | RipplePhase::Holding)
    }

    /// Whether a wave is on screen.
    #[inline]
    pub fn is_showing(&self) -> bool {
        self.wave.phase != RipplePhase::Idle && self.wave.opacity > 0.0
    }

    /// The wave, for tests and composition.
    pub fn state(&self) -> RippleState {
        self.wave
    }

    /// How far the press has come, `0..=1`: the share of the expansion done,
    /// `1` once grown, held or fading. The duration scale of the theme is
    /// already in it, and under reduced motion it is `1` from the press.
    pub fn progress(&self) -> f32 {
        let wave = &self.wave;
        match wave.phase {
            RipplePhase::Idle => 0.0,
            RipplePhase::Expanding if wave.expand_seconds > 0.0 => {
                (wave.elapsed_time / wave.expand_seconds).clamp(0.0, 1.0)
            }
            _ => 1.0,
        }
    }

    /// Writes the press into `primitive`, the control's container or state
    /// layer painted at the control's `rect`. `content` is the content color
    /// of the control, which the press takes unless the theme or the
    /// instance gives it another.
    ///
    /// With no press nothing is touched and the result is empty. The tint
    /// travels in the primitive's state color: when its state layer already
    /// shows another color the press comes back as a primitive of its own,
    /// to push right after `primitive`. A custom effect leaves `primitive`
    /// alone and comes back as the primitives its painter pushed.
    #[inline]
    pub fn paint(
        &self,
        theme: &ThemeManager,
        primitive: &mut GpuPrimitiveInstance,
        rect: LayoutRect,
        content: Argb,
    ) -> PressPaint {
        if !self.is_showing() {
            return PressPaint::default();
        }
        let center = [rect.x + self.wave.origin_x, rect.y + self.wave.origin_y];
        self.paint_wave(theme, primitive, center, self.wave.current_radius, content)
    }

    fn paint_wave(
        &self,
        theme: &ThemeManager,
        primitive: &mut GpuPrimitiveInstance,
        center: [f32; 2],
        radius: f32,
        content: Argb,
    ) -> PressPaint {
        let [r, g, b, a] = theme
            .ripple_color(&self.style, content)
            .to_linear_f32_rgba();
        write_wave(
            theme,
            primitive,
            &Press {
                effect: self.style.effect,
                reduced: self.reduced,
                center,
                radius,
                max_radius: self.wave.max_radius,
                progress: self.progress(),
                phase: self.wave.phase,
                color: [r, g, b, self.wave.opacity * a],
            },
        )
    }

    /// [`Self::paint`] for a state layer smaller than the control (the 40 dp
    /// circle of a switch or a checkbox): the wave grows from the centre of
    /// `primitive` to its corners, whatever point was pressed. As in
    /// [`Self::paint`], a primitive whose state layer shows another color
    /// is not touched and the press comes back as a primitive of its own.
    pub fn paint_centered(
        &self,
        theme: &ThemeManager,
        primitive: &mut GpuPrimitiveInstance,
        content: Argb,
    ) -> PressPaint {
        if !self.is_showing() {
            return PressPaint::default();
        }
        let [x, y, width, height] = primitive.bounds;
        let grown = self.wave.current_radius / self.wave.max_radius.max(f32::EPSILON);
        let reach = (width * width + height * height).sqrt() * 0.5 * 1.05;
        self.paint_wave(
            theme,
            primitive,
            [x + width * 0.5, y + height * 0.5],
            reach * grown.clamp(0.0, 1.0),
            content,
        )
    }

    /// The press as a primitive of its own on `rect` with corner `radii`,
    /// for a control with no container to carry it. Empty with no press.
    pub fn overlay(
        &self,
        theme: &ThemeManager,
        rect: LayoutRect,
        radii: [f32; 4],
        clip: LayoutRect,
        content: Argb,
    ) -> PressPaint {
        if !self.is_showing() {
            return PressPaint::default();
        }
        let mut wave = GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: radii,
            ..Default::default()
        };
        let mut out = self.paint(theme, &mut wave, rect, content);
        if wave.ripple_tinted() {
            // The blank primitive was free: the press rode in it.
            out.first = Some(wave);
        }
        out
    }
}

/// The primitives a press paints besides the one it was written into: none,
/// the press on a primitive of its own, or what a custom painter pushed.
/// Push them right after the primitive handed to the paint call
/// (`out.extend(paint)`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PressPaint {
    first: Option<GpuPrimitiveInstance>,
    rest: Vec<GpuPrimitiveInstance>,
}

impl PressPaint {
    /// One primitive.
    pub fn one(primitive: GpuPrimitiveInstance) -> Self {
        Self {
            first: Some(primitive),
            rest: Vec::new(),
        }
    }

    /// `primitive` (when there is one) followed by these primitives.
    #[must_use]
    pub fn after(mut self, primitive: Option<GpuPrimitiveInstance>) -> Self {
        if let Some(p) = primitive {
            if let Some(first) = self.first.replace(p) {
                self.rest.insert(0, first);
            }
        }
        self
    }

    /// Whether nothing is to be pushed.
    pub fn is_empty(&self) -> bool {
        self.first.is_none() && self.rest.is_empty()
    }

    /// How many primitives are to be pushed.
    pub fn len(&self) -> usize {
        usize::from(self.first.is_some()) + self.rest.len()
    }

    /// The primitives, in paint order.
    pub fn iter(&self) -> impl Iterator<Item = &GpuPrimitiveInstance> {
        self.first.iter().chain(self.rest.iter())
    }
}

impl IntoIterator for PressPaint {
    type Item = GpuPrimitiveInstance;
    type IntoIter = std::iter::Chain<
        std::option::IntoIter<GpuPrimitiveInstance>,
        std::vec::IntoIter<GpuPrimitiveInstance>,
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.first.into_iter().chain(self.rest)
    }
}

/// What a custom press painter receives (see [`register_press_effect`]).
///
/// `progress` is already adjusted: the theme's duration scale is in it, and
/// under reduced motion it is `1` from the press (and the press goes at the
/// release, with no fade). `color` is linear RGBA with the current strength
/// of the press in its alpha (the opacity of the style, falling to zero
/// while it fades). Points and rects are in logical dp of the window.
#[derive(Clone, Copy)]
pub struct PressEffectFrame<'a> {
    /// The theme the component paints with.
    pub theme: &'a ThemeManager,
    /// Where the press started (the centre for a keyboard activation or a
    /// centred press).
    pub point: [f32; 2],
    /// The radius the Material 3 wave would have now.
    pub radius: f32,
    /// The radius the wave reaches once fully grown.
    pub max_radius: f32,
    /// How far the expansion has come, `0..=1`.
    pub progress: f32,
    /// Growing, held or fading.
    pub phase: RipplePhase,
    /// The box the press is drawn on.
    pub rect: LayoutRect,
    /// Its corner radii (top left, top right, bottom right, bottom left).
    pub radii: [f32; 4],
    /// The clip of the component.
    pub clip: LayoutRect,
    /// Color of the press, linear RGBA; the alpha is its current strength.
    pub color: [f32; 4],
}

impl std::fmt::Debug for PressEffectFrame<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PressEffectFrame")
            .field("point", &self.point)
            .field("radius", &self.radius)
            .field("max_radius", &self.max_radius)
            .field("progress", &self.progress)
            .field("phase", &self.phase)
            .field("rect", &self.rect)
            .field("radii", &self.radii)
            .field("clip", &self.clip)
            .field("color", &self.color)
            .finish_non_exhaustive()
    }
}

/// Paints a custom press: pushes its primitives (drawn right over the
/// component) into the vector. The shader is the same as for any
/// primitive.
pub type PressEffectPainter = Rc<dyn Fn(&PressEffectFrame<'_>, &mut Vec<GpuPrimitiveInstance>)>;

iron_thread_store::thread_store! {
    /// The painters registered on this thread (the UI thread), by id.
    static PAINTERS: RefCell<Vec<(PressEffectId, PressEffectPainter)>> =
        const { RefCell::new(Vec::new()) };
}

/// Keeps `painter` for the life of the UI thread and returns its id, for
/// [`PressEffect::Custom`] in the theme, a `ThemeScope` or an instance.
///
/// Painters belong to the thread that registers them (the UI thread), not
/// to a theme: every theme and scope on that thread sees the same ids. An
/// id with no painter on the painting thread paints as
/// [`PressEffect::Ripple`]. Register once (at startup, or behind a
/// `thread_local!`): each call keeps a new painter.
///
/// ```
/// use iron_controls::widget_kit::ripple::{register_press_effect, press_effect_painter, PressEffectFrame};
/// use iron_engine_core::core::theme::ThemeManager;
/// use iron_engine_core::scene::instance::GpuPrimitiveInstance;
/// use md3_design::tokens::{PressEffect, RippleStyle};
/// use std::rc::Rc;
///
/// let glow = register_press_effect(Rc::new(
///     |frame: &PressEffectFrame<'_>, out: &mut Vec<GpuPrimitiveInstance>| {
///         out.push(GpuPrimitiveInstance {
///             bounds: frame.rect.to_array(),
///             clip_bounds: frame.clip.to_array(),
///             corner_radii: frame.radii,
///             bg_color: frame.color,
///             ..Default::default()
///         });
///     },
/// ));
/// let mut theme = ThemeManager::default();
/// theme.set_ripple(RippleStyle::DEFAULT.with_effect(PressEffect::Custom(glow)));
/// assert!(press_effect_painter(glow).is_some());
/// ```
pub fn register_press_effect(painter: PressEffectPainter) -> PressEffectId {
    let id = PressEffectId::fresh();
    PAINTERS.with(|p| p.borrow_mut().push((id, painter)));
    id
}

/// The painter registered under `id` on this thread, if any.
pub fn press_effect_painter(id: PressEffectId) -> Option<PressEffectPainter> {
    PAINTERS.with(|p| {
        p.borrow()
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, painter)| Rc::clone(painter))
    })
}

/// One press, ready to paint.
struct Press {
    effect: PressEffect,
    reduced: bool,
    /// The centre of the wave, a point of the window.
    center: [f32; 2],
    radius: f32,
    max_radius: f32,
    progress: f32,
    phase: RipplePhase,
    /// Linear RGBA, the alpha the current strength.
    color: [f32; 4],
}

/// How far a highlight reaches beyond the half diagonal of its box: the
/// wave of the shader falls off linearly to its radius, so a radius this
/// many times the box makes the overlay flat (within 0.1 % of its alpha).
const HIGHLIGHT_REACH: f32 = 1024.0;

/// The one place a press reaches the GPU: decides what the effect draws and
/// writes it into `primitive`, or returns it as primitives of their own.
///
/// The tint of the wave and of the highlight travels in the state color of
/// the primitive, so it rides in `primitive` only when that color is free:
/// no state layer showing, or one of the same color. Otherwise (and for a
/// primitive that is not [`MODE_CLASSIC`](GpuPrimitiveInstance::MODE_CLASSIC),
/// which draws no ripple) `primitive` is left as it is and the press comes
/// back on a primitive of its own. A custom painter never touches
/// `primitive`; an id with no painter draws the wave.
fn write_wave(
    theme: &ThemeManager,
    primitive: &mut GpuPrimitiveInstance,
    press: &Press,
) -> PressPaint {
    let [r, g, b, alpha] = press.color;
    let tint = [r, g, b];
    let (center, radius, alpha) = match press.effect {
        PressEffect::None => return PressPaint::default(),
        PressEffect::Highlight => {
            let [x, y, width, height] = primitive.bounds;
            let reach = (width * width + height * height).sqrt() * 0.5;
            (
                [x + width * 0.5, y + height * 0.5],
                reach.max(1.0) * HIGHLIGHT_REACH,
                alpha * press.progress,
            )
        }
        PressEffect::Custom(id) => match press_effect_painter(id) {
            Some(painter) => {
                let [x, y, width, height] = primitive.bounds;
                let [cx, cy, cw, ch] = primitive.clip_bounds;
                let frame = PressEffectFrame {
                    theme,
                    point: press.center,
                    radius: press.radius,
                    max_radius: press.max_radius,
                    progress: press.progress,
                    phase: press.phase,
                    rect: LayoutRect::new(x, y, width, height),
                    radii: primitive.corner_radii,
                    clip: LayoutRect::new(cx, cy, cw, ch),
                    color: press.color,
                };
                let mut out = PressPaint::default();
                painter(&frame, &mut out.rest);
                return out;
            }
            // Unknown id: the wave, with its rule for reduced motion.
            None if press.reduced => return PressPaint::default(),
            None => (press.center, press.radius, alpha),
        },
        PressEffect::Ripple => (press.center, press.radius, alpha),
    };
    let [x, y] = center;
    let layer = primitive.state_color;
    let free = layer[3] <= 0.0 || [layer[0], layer[1], layer[2]] == tint;
    if free && primitive.mode() == GpuPrimitiveInstance::MODE_CLASSIC {
        primitive.set_ripple(x, y, radius, alpha, tint);
        return PressPaint::default();
    }
    PressPaint::one(
        GpuPrimitiveInstance {
            bounds: primitive.bounds,
            clip_bounds: primitive.clip_bounds,
            corner_radii: primitive.corner_radii,
            notch_data: [0.0, 0.0, 0.0, primitive.corner_geometry_flag()],
            ..Default::default()
        }
        .with_ripple(x, y, radius, alpha, tint),
    )
}

/// The item an event would start a wave on; see [`ItemRipple::target`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RippleTarget {
    /// The event starts no wave.
    None,
    /// The item under the pointer.
    Pointed,
    /// The item that has the focus.
    Focused,
}

/// [`Ripple`] for a component with many pressable items (the buttons of a
/// group, the segments of a segmented button, the rows of a list): one wave,
/// on the item that was pressed last, named by a key `K`.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRipple<K> {
    item: Option<K>,
    ripple: Ripple,
}

impl<K> Default for ItemRipple<K> {
    fn default() -> Self {
        Self {
            item: None,
            ripple: Ripple::default(),
        }
    }
}

impl<K: Copy + PartialEq> ItemRipple<K> {
    /// Call from `layout`: see [`Ripple::sync`].
    #[inline]
    pub fn sync(&mut self, ctx: &CssContext, local: &StyleOverride) -> bool {
        self.ripple.sync(ctx, local)
    }

    /// See [`Ripple::set_reduced_motion`].
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.ripple.set_reduced_motion(reduced);
    }

    /// Which item `event` would start a wave on, so the owner looks up its
    /// box only then: the item under the pointer for a press, the focused
    /// one for Enter or Space, none for any other event, for a disabled
    /// component and with the ripple off.
    #[inline]
    pub fn target(&self, event: &DomEvent, disabled: bool) -> RippleTarget {
        if disabled || !self.ripple.is_enabled() {
            return RippleTarget::None;
        }
        match event.kind {
            DomEventKind::PointerDown { .. } => RippleTarget::Pointed,
            DomEventKind::KeyDown { .. } if activation_key(event) == ActivationKey::Press => {
                RippleTarget::Focused
            }
            _ => RippleTarget::None,
        }
    }

    /// Follows `event`: with `item`, the item [`Self::target`] asked for and
    /// its box, a press starts the wave where the pointer is and a new press
    /// of Enter or Space starts it at the centre (any other key, and the
    /// repeat of a held one, start nothing, whatever `item` is); the
    /// release, a cancelled pointer and the loss of focus let it fade.
    /// `true` when a wave started or began to fade, so the owner asks for
    /// frames.
    #[inline]
    pub fn track(&mut self, event: &DomEvent, item: Option<(K, LayoutRect)>) -> bool {
        match (&event.kind, item) {
            (
                DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel | DomEventKind::Blur,
                _,
            ) => self.ripple.end(),
            (DomEventKind::PointerDown { .. }, Some((key, rect))) => {
                self.item = Some(key);
                self.ripple.press(event.client_x, event.client_y, rect)
            }
            (DomEventKind::KeyDown { .. }, Some((key, rect)))
                if activation_key(event) == ActivationKey::Press =>
            {
                self.item = Some(key);
                self.ripple.tap(rect)
            }
            _ => false,
        }
    }

    /// Advances the wave by `dt` seconds.
    #[inline]
    pub fn tick(&mut self, dt: f32) -> RippleFrame {
        self.ripple.tick(dt)
    }

    /// See [`Ripple::is_idle`].
    #[inline]
    pub fn is_idle(&self) -> bool {
        self.ripple.is_idle()
    }

    /// The item the wave is on, while one shows.
    pub fn item(&self) -> Option<K> {
        self.item.filter(|_| self.ripple.is_showing())
    }

    /// [`Ripple::paint`] for the item `key` painted at `rect`: writes the
    /// wave only into the primitive of the item it is on.
    #[inline]
    pub fn paint(
        &self,
        theme: &ThemeManager,
        key: K,
        primitive: &mut GpuPrimitiveInstance,
        rect: LayoutRect,
        content: Argb,
    ) -> PressPaint {
        if self.item != Some(key) {
            return PressPaint::default();
        }
        self.ripple.paint(theme, primitive, rect, content)
    }

    /// [`Ripple::overlay`] for the item `key` at `rect`.
    pub fn overlay(
        &self,
        theme: &ThemeManager,
        key: K,
        rect: LayoutRect,
        radii: [f32; 4],
        clip: LayoutRect,
        content: Argb,
    ) -> PressPaint {
        if self.item != Some(key) {
            return PressPaint::default();
        }
        self.ripple.overlay(theme, rect, radii, clip, content)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use md3_design::color_role::ColorRole;
    use md3_design::tokens::{InteractionEffects, RipplePatch};
    use md3_design::{DesignConfig, ThemeOverride};

    const RECT: LayoutRect = LayoutRect {
        x: 10.0,
        y: 20.0,
        width: 100.0,
        height: 40.0,
    };

    fn down(x: f32, y: f32) -> DomEvent {
        DomEvent::pointer_down(x, y, 0)
    }

    fn ctx_of(theme: &ThemeManager) -> CssContext {
        CssContext::new(800.0, 600.0)
            .with_effects(theme.interaction_effects())
            .with_motion(theme.motion())
    }

    fn container() -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bounds: RECT.to_array(),
            bg_color: [0.2, 0.2, 0.2, 1.0],
            ..Default::default()
        }
    }

    #[test]
    fn the_default_ripple_has_the_values_of_the_first_version() {
        let mut ripple = Ripple::default();
        assert!(ripple.track(&down(30.0, 30.0), RECT, false));
        let wave = ripple.state();
        assert_eq!(wave.opacity, 0.12);
        assert_eq!((wave.expand_seconds, wave.fade_seconds), (0.225, 0.150));
        assert_eq!((wave.origin_x, wave.origin_y), (20.0, 10.0));
        // The same wave as the engine started with its constants.
        let mut old = RippleState::default();
        old.start_press(20.0, 10.0, RECT.width, RECT.height);
        assert_eq!(wave, old);
    }

    #[test]
    fn a_wave_of_the_keyboard_grows_from_the_centre_and_fades_by_itself() {
        let mut ripple = Ripple::default();
        assert!(ripple.tap(RECT));
        let wave = ripple.state();
        assert_eq!((wave.origin_x, wave.origin_y), (50.0, 20.0));
        let mut grown = 0.0_f32;
        let mut frames = 0;
        while !ripple.is_idle() || frames == 0 {
            let frame = ripple.tick(0.016);
            grown = grown.max(ripple.state().current_radius);
            frames += 1;
            assert!(frames < 60, "the wave ends");
            if !frame.more {
                break;
            }
        }
        assert!(grown > 0.0, "the wave was seen");
        assert_eq!(ripple.state().phase, RipplePhase::Idle);
        assert_eq!(ripple.tick(0.016), RippleFrame::default());
    }

    #[test]
    fn a_ripple_turned_off_starts_nothing_and_asks_for_no_frame() {
        let off_theme = ThemeManager::from_config(
            DesignConfig::default()
                .with_interaction_effects(InteractionEffects::DEFAULT.without_ripple()),
        )
        .unwrap_or_default();
        let scoped = ThemeManager::default().derive(&ThemeOverride::new().without_ripple());
        let by_instance = StyleOverride::NONE.without_ripple();
        for (theme, local) in [
            (&off_theme, StyleOverride::NONE),
            (&scoped, StyleOverride::NONE),
            (&ThemeManager::default(), by_instance),
        ] {
            let mut ripple = Ripple::default();
            ripple.sync(&ctx_of(theme), &local);
            assert!(!ripple.track(&down(30.0, 30.0), RECT, false));
            assert_eq!(ripple.tick(0.016), RippleFrame::default());
            assert!(ripple.is_idle());
            let mut primitive = container();
            assert!(ripple
                .paint(theme, &mut primitive, RECT, Argb::WHITE)
                .is_empty());
            assert_eq!(primitive, container());
            assert!(ripple
                .overlay(theme, RECT, [0.0; 4], RECT, Argb::WHITE)
                .is_empty());
        }
        // Reduced motion and a disabled control start nothing either.
        let mut ripple = Ripple::default();
        ripple.set_reduced_motion(true);
        assert!(!ripple.track(&down(30.0, 30.0), RECT, false));
        let mut ripple = Ripple::default();
        assert!(!ripple.track(&down(30.0, 30.0), RECT, true));
        assert!(!ripple.track(&down(300.0, 30.0), RECT, false), "outside");
    }

    #[test]
    fn turning_the_ripple_off_removes_a_wave_in_progress() {
        let theme = ThemeManager::default();
        let mut ripple = Ripple::default();
        ripple.sync(&ctx_of(&theme), &StyleOverride::NONE);
        ripple.track(&down(30.0, 30.0), RECT, false);
        assert!(ripple.is_showing());
        assert!(ripple.sync(&ctx_of(&theme), &StyleOverride::NONE.without_ripple()));
        assert!(!ripple.is_showing());
    }

    #[test]
    fn the_wave_goes_into_the_container_with_the_flag_and_the_color() {
        let theme = ThemeManager::default();
        let mut ripple = Ripple::default();
        ripple.sync(&ctx_of(&theme), &StyleOverride::NONE);
        ripple.track(&down(30.0, 30.0), RECT, false);
        assert!(ripple.tick(0.05).more);
        let content = Argb::from_rgb(10, 200, 30);
        let mut primitive = container();
        assert!(ripple
            .paint(&theme, &mut primitive, RECT, content)
            .is_empty());
        assert!(primitive.ripple_tinted());
        let [r, g, b, _] = content.to_linear_f32_rgba();
        assert_eq!(primitive.state_color, [r, g, b, 0.0]);
        assert_eq!(primitive.ripple_data[0], 30.0);
        assert_eq!(primitive.ripple_data[1], 30.0);
        assert!(primitive.ripple_data[2] > 0.0);
        assert_eq!(primitive.ripple_data[3], 0.12);
        // The fill and the border style stay as they were.
        assert_eq!(primitive.bg_color, container().bg_color);
        assert_eq!(primitive.style_flags() & 3, 0);
    }

    #[test]
    fn a_recolored_ripple_reaches_the_primitive_from_theme_scope_and_instance() {
        let red = Argb::from_rgb(200, 0, 0);
        let themed = ThemeManager::from_config(
            DesignConfig::default().with_ripple(RippleStyle::DEFAULT.with_color(red)),
        )
        .unwrap_or_default();
        let scoped = ThemeManager::default()
            .derive(&ThemeOverride::new().with_ripple(RipplePatch::NONE.color(red)));
        let plain = ThemeManager::default();
        let by_instance = StyleOverride::NONE.ripple(RipplePatch::NONE.color(red).opacity(0.5));
        for (theme, local, alpha) in [
            (&themed, StyleOverride::NONE, 0.12),
            (&scoped, StyleOverride::NONE, 0.12),
            (&plain, by_instance, 0.5),
        ] {
            let mut ripple = Ripple::default();
            ripple.sync(&ctx_of(theme), &local);
            ripple.track(&down(30.0, 30.0), RECT, false);
            let mut primitive = container();
            assert!(ripple
                .paint(theme, &mut primitive, RECT, Argb::WHITE)
                .is_empty());
            let [r, g, b, _] = red.to_linear_f32_rgba();
            assert_eq!(primitive.state_color, [r, g, b, 0.0]);
            assert_eq!(primitive.ripple_data[3], alpha);
            assert!(primitive.ripple_tinted());
        }
        // A role of the scheme follows the theme.
        let mut ripple = Ripple::default();
        ripple.sync(
            &ctx_of(&plain),
            &StyleOverride::NONE.ripple(RipplePatch::NONE.color(ColorRole::Tertiary)),
        );
        ripple.track(&down(30.0, 30.0), RECT, false);
        let mut primitive = container();
        ripple.paint(&plain, &mut primitive, RECT, Argb::WHITE);
        let [r, g, b, _] = plain.scheme().tertiary.to_linear_f32_rgba();
        assert_eq!(primitive.state_color, [r, g, b, 0.0]);
    }

    #[test]
    fn a_state_layer_of_another_color_gets_the_wave_in_a_second_primitive() {
        let theme = ThemeManager::default();
        let mut ripple = Ripple::default();
        ripple.sync(
            &ctx_of(&theme),
            &StyleOverride::NONE.ripple(RipplePatch::NONE.color(Argb::from_rgb(200, 0, 0))),
        );
        ripple.track(&down(30.0, 30.0), RECT, false);
        let mut primitive = container();
        primitive.state_color = [1.0, 1.0, 1.0, 0.08];
        primitive.corner_radii = [8.0; 4];
        let wave = ripple
            .paint(&theme, &mut primitive, RECT, Argb::WHITE)
            .into_iter()
            .next()
            .expect("a second primitive");
        // The container keeps its layer and gets no wave.
        assert_eq!(primitive.state_color, [1.0, 1.0, 1.0, 0.08]);
        assert_eq!(primitive.ripple_data, [0.0; 4]);
        assert!(wave.ripple_tinted());
        assert_eq!(wave.bounds, primitive.bounds);
        assert_eq!(wave.corner_radii, [8.0; 4]);
        assert_eq!(wave.bg_color, [0.0; 4]);
        // The same color as the layer rides in the container.
        let mut same = Ripple::default();
        same.track(&down(30.0, 30.0), RECT, false);
        let mut primitive = container();
        primitive.state_color = [1.0, 1.0, 1.0, 0.08];
        assert!(same
            .paint(&theme, &mut primitive, RECT, Argb::WHITE)
            .is_empty());
        assert_eq!(primitive.state_color, [1.0, 1.0, 1.0, 0.08]);
        assert!(primitive.ripple_tinted());
    }

    #[test]
    fn the_wave_grows_holds_fades_and_stops_asking_for_frames() {
        let mut ripple = Ripple::default();
        ripple.track(&down(30.0, 30.0), RECT, false);
        let mut frames = 0;
        while ripple.tick(0.016).more {
            frames += 1;
            assert!(frames < 100);
        }
        // 225 ms at 16 ms a frame.
        assert_eq!(frames, 14);
        assert!(ripple.is_idle(), "holding asks for no frame");
        assert_eq!(ripple.tick(0.016), RippleFrame::default());
        assert!(ripple.track(&DomEvent::pointer_up(30.0, 30.0, 0), RECT, false));
        let mut frames = 0;
        loop {
            let frame = ripple.tick(0.016);
            assert!(frame.repaint, "the last step repaints too");
            if !frame.more {
                break;
            }
            frames += 1;
            assert!(frames < 100);
        }
        assert!(!ripple.is_showing());
        assert_eq!(ripple.tick(0.016), RippleFrame::default());
    }

    #[test]
    fn the_duration_scale_and_the_scope_change_the_wave_of_the_subtree_only() {
        let root = ThemeManager::default();
        let scoped = root.derive(
            &ThemeOverride::new()
                .with_duration_scale(2.0)
                .with_ripple(RipplePatch::NONE.durations(0.1, 0.05)),
        );
        let mut inside = Ripple::default();
        inside.sync(&ctx_of(&scoped), &StyleOverride::NONE);
        let mut outside = Ripple::default();
        outside.sync(&ctx_of(&root), &StyleOverride::NONE);
        assert_eq!((inside.style().expand, inside.style().fade), (0.2, 0.1));
        assert_eq!(outside.style(), RippleStyle::DEFAULT);
    }

    #[test]
    fn high_contrast_drops_the_ripple_color_and_keeps_its_opacity() {
        use md3_design::SystemUiPreferences;
        let mut theme = ThemeManager::from_config(
            DesignConfig::default().with_ripple(
                RippleStyle::DEFAULT
                    .with_color(Argb::from_rgb(200, 0, 0))
                    .with_opacity(0.3),
            ),
        )
        .unwrap_or_default();
        theme.set_system_preferences(SystemUiPreferences {
            high_contrast: Some(true),
            ..Default::default()
        });
        let mut ripple = Ripple::default();
        ripple.sync(&ctx_of(&theme), &StyleOverride::NONE);
        ripple.track(&down(30.0, 30.0), RECT, false);
        let mut primitive = container();
        ripple.paint(&theme, &mut primitive, RECT, Argb::WHITE);
        assert_eq!(primitive.state_color, [1.0, 1.0, 1.0, 0.0]);
        assert_eq!(primitive.ripple_data[3], 0.3);
    }

    fn key(key_code: u32) -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code,
            shift: false,
            ctrl: false,
            alt: false,
        })
    }

    #[test]
    fn a_centred_wave_leaves_a_state_layer_of_another_color_alone() {
        let theme = ThemeManager::default();
        let red = Argb::from_rgb(200, 0, 0);
        let mut ripple = Ripple::default();
        ripple.sync(
            &ctx_of(&theme),
            &StyleOverride::NONE.ripple(RipplePatch::NONE.color(red)),
        );
        ripple.track(&down(30.0, 30.0), RECT, false);
        assert!(ripple.tick(0.05).more);
        // A layer of another color: the primitive is not touched and the
        // wave comes back on the same box, centred.
        let mut primitive = container();
        primitive.state_color = [1.0, 1.0, 1.0, 0.08];
        primitive.corner_radii = [20.0; 4];
        let before = primitive;
        let wave = ripple
            .paint_centered(&theme, &mut primitive, Argb::WHITE)
            .into_iter()
            .next()
            .expect("a second primitive");
        assert_eq!(primitive, before);
        assert!(wave.ripple_tinted());
        assert_eq!(wave.bounds, before.bounds);
        assert_eq!(wave.corner_radii, [20.0; 4]);
        let [r, g, b, _] = red.to_linear_f32_rgba();
        assert_eq!(wave.state_color, [r, g, b, 0.0]);
        assert_eq!(
            (wave.ripple_data[0], wave.ripple_data[1]),
            (RECT.x + RECT.width * 0.5, RECT.y + RECT.height * 0.5)
        );
        assert!(wave.ripple_data[2] > 0.0);
        // A free state color (no layer, or one of the same color) carries
        // the wave in the primitive itself.
        let mut free = container();
        assert!(ripple
            .paint_centered(&theme, &mut free, Argb::WHITE)
            .is_empty());
        assert!(free.ripple_tinted());
        assert_eq!(free.state_color, [r, g, b, 0.0]);
        assert_eq!(free.ripple_data, wave.ripple_data);
        let mut same = container();
        same.state_color = [r, g, b, 0.08];
        assert!(ripple
            .paint_centered(&theme, &mut same, Argb::WHITE)
            .is_empty());
        assert_eq!(same.state_color, [r, g, b, 0.08]);
        assert!(same.ripple_tinted());
        // No wave: nothing is written.
        let mut idle = container();
        assert!(Ripple::default()
            .paint_centered(&theme, &mut idle, Argb::WHITE)
            .is_empty());
        assert_eq!(idle, container());
    }

    #[test]
    fn an_item_ripple_starts_from_the_keyboard_only_on_an_activation_key() {
        use crate::widget_kit::expressive_support::{KEY_ENTER, KEY_SPACE};
        let item = Some((3_usize, RECT));
        for code in [KEY_ENTER, KEY_SPACE] {
            let mut ripple = ItemRipple::<usize>::default();
            assert_eq!(ripple.target(&key(code), false), RippleTarget::Focused);
            assert!(ripple.track(&key(code), item));
            assert_eq!(ripple.item(), Some(3));
        }
        // Any other key starts nothing, even when the owner hands an item
        // without asking `target` first.
        let other = iron_engine_core::core::keyboard::KeyCode::Tab.vk();
        let mut ripple = ItemRipple::<usize>::default();
        assert_eq!(ripple.target(&key(other), false), RippleTarget::None);
        assert!(!ripple.track(&key(other), item));
        assert_eq!(ripple.item(), None);
        assert!(ripple.is_idle());
        assert_eq!(ripple.tick(0.016), RippleFrame::default());
    }

    #[test]
    fn an_item_ripple_paints_only_the_item_that_was_pressed() {
        let theme = ThemeManager::default();
        let mut ripple = ItemRipple::<usize>::default();
        let other = LayoutRect::new(120.0, 20.0, 100.0, 40.0);
        assert_eq!(
            ripple.target(&down(130.0, 30.0), false),
            RippleTarget::Pointed
        );
        assert!(ripple.track(&down(130.0, 30.0), Some((1, other))));
        assert_eq!(ripple.item(), Some(1));
        let mut first = container();
        assert!(ripple
            .paint(&theme, 0, &mut first, RECT, Argb::WHITE)
            .is_empty());
        assert_eq!(first, container());
        let mut second = container();
        ripple.paint(&theme, 1, &mut second, other, Argb::WHITE);
        assert!(second.ripple_tinted());
        assert_eq!(second.ripple_data[0], 130.0);
        // No item under the pointer, a disabled owner or the ripple off:
        // nothing starts, and the owner is not asked for a box.
        let mut none = ItemRipple::<usize>::default();
        assert!(!none.track(&down(1.0, 1.0), None));
        assert!(none.is_idle());
        assert_eq!(none.target(&down(1.0, 1.0), true), RippleTarget::None);
        assert_eq!(
            none.target(&DomEvent::pointer_move(1.0, 1.0), false),
            RippleTarget::None
        );
        none.set_reduced_motion(true);
        assert_eq!(none.target(&down(130.0, 30.0), false), RippleTarget::None);
        assert!(!none.track(&down(130.0, 30.0), Some((1, other))));
    }

    /// The same press effect set three ways: in the theme, in a scope and
    /// on the instance (over the default theme).
    fn three_ways(effect: PressEffect) -> Vec<(ThemeManager, StyleOverride)> {
        vec![
            (
                ThemeManager::from_config(
                    DesignConfig::default().with_ripple(RippleStyle::DEFAULT.with_effect(effect)),
                )
                .unwrap_or_default(),
                StyleOverride::NONE,
            ),
            (
                ThemeManager::default()
                    .derive(&ThemeOverride::new().with_ripple(RipplePatch::NONE.effect(effect))),
                StyleOverride::NONE,
            ),
            (
                ThemeManager::default(),
                StyleOverride::NONE.ripple(RipplePatch::NONE.effect(effect)),
            ),
        ]
    }

    #[test]
    fn press_effect_none_paints_no_press_but_the_hover_layer_still_shows() {
        use crate::widget_kit::state_fade::StateMix;
        use crate::widget_kit::state_layer::StateLayer;
        for (theme, local) in three_ways(PressEffect::None) {
            let ctx = ctx_of(&theme);
            let mut ripple = Ripple::default();
            ripple.sync(&ctx, &local);
            assert_eq!(ripple.style().effect, PressEffect::None);
            assert!(!ripple.track(&down(30.0, 30.0), RECT, false));
            assert_eq!(ripple.tick(0.05), RippleFrame::default());
            let mut primitive = container();
            assert!(ripple
                .paint(&theme, &mut primitive, RECT, Argb::WHITE)
                .is_empty());
            assert_eq!(primitive, container());
            // The hover layer of the same control is not touched.
            let mut layer = StateLayer::default();
            layer.sync_effects(&ctx, &local);
            layer.set_levels(theme.state_layers(), false);
            layer.track(&DomEvent::pointer_move(30.0, 30.0), RECT, false);
            for _ in 0..60 {
                layer.tick(0.016, false);
            }
            let hover: Vec<_> = layer
                .styled_instance(
                    &theme,
                    &StateMix::NONE,
                    RECT.to_array(),
                    0.0,
                    Argb::WHITE,
                    RECT,
                )
                .into_iter()
                .collect();
            assert_eq!(hover.len(), 1);
            assert!(hover[0].bg_color[3] > 0.0, "hover still paints");
            // A press adds a press layer but no wave.
            layer.track(&down(30.0, 30.0), RECT, false);
            layer.tick(0.05, false);
            let pressed: Vec<_> = layer
                .styled_instance(
                    &theme,
                    &StateMix::NONE,
                    RECT.to_array(),
                    0.0,
                    Argb::WHITE,
                    RECT,
                )
                .into_iter()
                .collect();
            assert_eq!(pressed.len(), 1);
            assert!(!pressed[0].ripple_tinted());
            assert_eq!(pressed[0].ripple_data, [0.0; 4]);
        }
    }

    #[test]
    fn press_effect_highlight_paints_a_flat_overlay_that_does_not_grow() {
        for (theme, local) in three_ways(PressEffect::Highlight) {
            let mut ripple = Ripple::default();
            ripple.sync(&ctx_of(&theme), &local);
            assert!(ripple.track(&down(30.0, 30.0), RECT, false));
            let mut frames = Vec::new();
            for _ in 0..3 {
                ripple.tick(0.05);
                let mut primitive = container();
                assert!(ripple
                    .paint(&theme, &mut primitive, RECT, Argb::WHITE)
                    .is_empty());
                assert!(primitive.ripple_tinted());
                frames.push(primitive.ripple_data);
            }
            let centre = (RECT.x + RECT.width * 0.5, RECT.y + RECT.height * 0.5);
            for data in &frames {
                // Centred on the box, whatever point was pressed, with one
                // radius far past its corners: flat over the whole box.
                assert_eq!((data[0], data[1]), centre);
                assert_eq!(data[2], frames[0][2]);
                let corner = (RECT.width * RECT.width + RECT.height * RECT.height).sqrt() * 0.5;
                assert!(1.0 - corner / data[2] > 0.999);
            }
            // It fades in while pressed...
            assert!(frames[0][3] < frames[1][3] && frames[1][3] <= frames[2][3]);
            while ripple.tick(0.05).more {}
            let mut held = container();
            let _ = ripple.paint(&theme, &mut held, RECT, Argb::WHITE);
            assert_eq!(held.ripple_data[3], 0.12);
            // ...and out after the release.
            ripple.release();
            ripple.tick(0.05);
            let mut fading = container();
            let _ = ripple.paint(&theme, &mut fading, RECT, Argb::WHITE);
            assert!(fading.ripple_data[3] < 0.12 && fading.ripple_data[3] > 0.0);
            assert_eq!(fading.ripple_data[2], frames[0][2]);
        }
    }

    #[test]
    fn press_effect_highlight_shows_at_once_under_reduced_motion() {
        let (theme, local) = three_ways(PressEffect::Highlight).remove(2);
        let mut ripple = Ripple::default();
        ripple.sync(&ctx_of(&theme), &local);
        ripple.set_reduced_motion(true);
        assert!(ripple.track(&down(30.0, 30.0), RECT, false));
        assert_eq!(ripple.progress(), 1.0);
        let mut primitive = container();
        let _ = ripple.paint(&theme, &mut primitive, RECT, Argb::WHITE);
        assert_eq!(primitive.ripple_data[3], 0.12);
        ripple.tick(0.016);
        ripple.release();
        ripple.tick(0.016);
        assert!(!ripple.is_showing(), "gone at the release, no fade");
        // The wave keeps its rule: nothing under reduced motion.
        let mut wave = Ripple::default();
        wave.set_reduced_motion(true);
        assert!(!wave.track(&down(30.0, 30.0), RECT, false));
    }

    type Seen = Rc<RefCell<Vec<(PressEffectFrameData, usize)>>>;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct PressEffectFrameData {
        point: [f32; 2],
        radius: f32,
        max_radius: f32,
        progress: f32,
        rect: LayoutRect,
        radii: [f32; 4],
        clip: LayoutRect,
        color: [f32; 4],
    }

    fn recording_painter() -> (PressEffectId, Seen) {
        let seen: Seen = Rc::default();
        let log = Rc::clone(&seen);
        let id = register_press_effect(Rc::new(
            move |frame: &PressEffectFrame<'_>, out: &mut Vec<GpuPrimitiveInstance>| {
                log.borrow_mut().push((
                    PressEffectFrameData {
                        point: frame.point,
                        radius: frame.radius,
                        max_radius: frame.max_radius,
                        progress: frame.progress,
                        rect: frame.rect,
                        radii: frame.radii,
                        clip: frame.clip,
                        color: frame.color,
                    },
                    out.len(),
                ));
                out.push(GpuPrimitiveInstance {
                    bounds: frame.rect.to_array(),
                    bg_color: frame.color,
                    ..Default::default()
                });
            },
        ));
        (id, seen)
    }

    #[test]
    fn press_effect_custom_calls_the_registered_painter_with_the_frame() {
        let (id, seen) = recording_painter();
        let red = Argb::from_rgb(200, 0, 0);
        for (theme, local) in three_ways(PressEffect::Custom(id)) {
            seen.borrow_mut().clear();
            let local = local.ripple(local.ripple.merged_over(RipplePatch::NONE.color(red)));
            let mut ripple = Ripple::default();
            ripple.sync(&ctx_of(&theme), &local);
            assert!(ripple.track(&down(30.0, 30.0), RECT, false));
            ripple.tick(0.1125);
            let mut primitive = container();
            primitive.corner_radii = [6.0; 4];
            primitive.clip_bounds = [0.0, 0.0, 500.0, 400.0];
            let before = primitive;
            let painted: Vec<_> = ripple
                .paint(&theme, &mut primitive, RECT, Argb::WHITE)
                .into_iter()
                .collect();
            assert_eq!(primitive, before, "the painter never touches the container");
            assert_eq!(painted.len(), 1);
            let [r, g, b, _] = red.to_linear_f32_rgba();
            assert_eq!(painted[0].bg_color, [r, g, b, 0.12]);
            let frames = seen.borrow();
            assert_eq!(frames.len(), 1);
            let (frame, _) = frames[0];
            let wave = ripple.state();
            assert_eq!(frame.point, [30.0, 30.0]);
            assert_eq!(frame.radius, wave.current_radius);
            assert_eq!(frame.max_radius, wave.max_radius);
            assert!((frame.progress - 0.5).abs() < 1e-4, "{}", frame.progress);
            assert_eq!(frame.rect, RECT);
            assert_eq!(frame.radii, [6.0; 4]);
            assert_eq!(frame.clip, LayoutRect::new(0.0, 0.0, 500.0, 400.0));
            assert_eq!(frame.color, [r, g, b, 0.12]);
        }
        // The duration scale is already in the progress.
        let slow = ThemeManager::default().derive(&ThemeOverride::new().with_duration_scale(2.0));
        let mut ripple = Ripple::default();
        ripple.sync(
            &ctx_of(&slow),
            &StyleOverride::NONE.ripple(RipplePatch::NONE.effect(PressEffect::Custom(id))),
        );
        ripple.track(&down(30.0, 30.0), RECT, false);
        ripple.tick(0.1125);
        assert!((ripple.progress() - 0.25).abs() < 1e-4);
        // Under reduced motion it is 1 from the press.
        ripple.set_reduced_motion(true);
        assert!(ripple.track(&down(30.0, 30.0), RECT, false));
        seen.borrow_mut().clear();
        let mut primitive = container();
        let _ = ripple.paint(&slow, &mut primitive, RECT, Argb::WHITE);
        assert_eq!(seen.borrow()[0].0.progress, 1.0);
    }

    #[test]
    fn press_effect_custom_reaches_the_overlay_and_the_centred_layer() {
        let theme = ThemeManager::default();
        let (id, seen) = recording_painter();
        let local = StyleOverride::NONE.ripple(RipplePatch::NONE.effect(PressEffect::Custom(id)));
        let mut ripple = Ripple::default();
        ripple.sync(&ctx_of(&theme), &local);
        ripple.track(&down(30.0, 30.0), RECT, false);
        let overlay = ripple.overlay(&theme, RECT, [4.0; 4], RECT, Argb::WHITE);
        assert_eq!(overlay.len(), 1, "only what the painter pushed");
        assert!(!overlay.iter().any(GpuPrimitiveInstance::ripple_tinted));
        let mut circle = container();
        let centred = ripple.paint_centered(&theme, &mut circle, Argb::WHITE);
        assert_eq!(centred.len(), 1);
        assert_eq!(circle, container());
        assert_eq!(
            seen.borrow()[1].0.point,
            [RECT.x + RECT.width * 0.5, RECT.y + RECT.height * 0.5]
        );
        let mut items = ItemRipple::<usize>::default();
        items.sync(&ctx_of(&theme), &local);
        items.track(&down(30.0, 30.0), Some((2, RECT)));
        let mut row = container();
        assert_eq!(items.paint(&theme, 2, &mut row, RECT, Argb::WHITE).len(), 1);
        assert_eq!(row, container());
    }

    #[test]
    fn an_unknown_press_effect_id_paints_the_wave() {
        let unknown = PressEffectId::fresh();
        assert!(press_effect_painter(unknown).is_none());
        for (theme, local) in three_ways(PressEffect::Custom(unknown)) {
            let mut custom = Ripple::default();
            custom.sync(&ctx_of(&theme), &local);
            let mut wave = Ripple::default();
            wave.sync(&ctx_of(&theme), &StyleOverride::NONE);
            for ripple in [&mut custom, &mut wave] {
                assert!(ripple.track(&down(30.0, 30.0), RECT, false));
                ripple.tick(0.05);
            }
            let (mut a, mut b) = (container(), container());
            assert!(custom.paint(&theme, &mut a, RECT, Argb::WHITE).is_empty());
            assert!(wave.paint(&theme, &mut b, RECT, Argb::WHITE).is_empty());
            assert!(a.ripple_tinted());
            assert_eq!(a, b);
            // Under reduced motion it keeps the rule of the wave: nothing.
            custom.set_reduced_motion(true);
            assert!(custom.track(&down(30.0, 30.0), RECT, false));
            let mut c = container();
            assert!(custom.paint(&theme, &mut c, RECT, Argb::WHITE).is_empty());
            assert_eq!(c, container());
        }
    }
}
