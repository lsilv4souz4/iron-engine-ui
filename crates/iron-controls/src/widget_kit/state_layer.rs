//! # Common MD3 state layer
//!
//! Hover, focus and pressed shared by switch, checkbox, chip, FAB and
//! the MDI window buttons. Opacity follows `StateLayerOpacity` (8/10/10 %) and is
//! animated by [`InteractiveTransition`], which respects reduced motion. The
//! press [`Ripple`] of the control lives here too.
//!
//! The theme can turn the state layer off
//! ([`InteractionEffects::state_layer`](md3_design::tokens::InteractionEffects)):
//! the opacities it hands out (`ctx.state_layers`, `theme.state_layers()`)
//! are then zero for hover, focus, press and drag, so [`StateLayer::target`],
//! [`InteractionFlags::opacity_with`](super::expressive_support::InteractionFlags::opacity_with)
//! and every caller of [`state_layer`] with a theme opacity paint nothing,
//! with no test of their own.

use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use md3_design::tokens::StateLayerOpacity;

use crate::widget_kit::ripple::{PressPaint, Ripple};
use crate::widget_kit::state_fade::{StateFade, StateMix};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::css::values::CssContext;

use crate::widget_kit::expressive_support::{activation_key, with_opacity, ActivationKey};

use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::widget::EventResponse;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

/// MD3 opacity of disabled content (38 %).
pub const DISABLED_CONTENT: f32 = StateLayerOpacity::DISABLED_CONTENT;
/// MD3 opacity of a disabled container (12 %).
pub const DISABLED_CONTAINER: f32 = StateLayerOpacity::DISABLED_CONTAINER;

/// Linear state layer color, with the opacity multiplied into alpha.
///
/// Stateless: the hover/focus/pressed tracking and the animated opacity of the
/// classic widgets live in [`StateLayer`].
pub fn state_layer(color: Argb, opacity: f32) -> [f32; 4] {
    let mut rgba = color.to_linear_f32_rgba();
    rgba[3] *= opacity.clamp(0.0, 1.0);
    rgba
}

/// Material 3 ratio between the layer of an item that is open or active
/// (12 %) and the layer of a press (10 %).
const ACTIVATED_OVER_PRESS: f32 = 1.2;

/// Opacity of the layer of an item that is open or active (a bar title whose
/// menu shows): the press opacity of `levels` times 1.2, on a grid of a
/// hundredth of a percent, so the Material 3 press (10 %) gives exactly
/// 12 %. Zero when the theme turned the state layer off.
pub fn activated_opacity(levels: &StateLayerOpacity) -> f32 {
    ((levels.press * ACTIVATED_OVER_PRESS * 1e4).round() / 1e4).clamp(0.0, 1.0)
}

/// State layer of the classic MD3 widgets (switch, checkbox, chip, FAB).
///
/// Not to be confused with [`expressive_support::state_layer`](iron_controls::widget_kit::expressive_support::state_layer),
/// which only multiplies the opacity into the linear color. This struct tracks
/// hover/focus/pressed and animates the opacity with [`InteractiveTransition`]
/// (the fast-effects spring of the theme, taken in [`Self::sync_styles`];
/// opacity clamped to 0..=1).
/// `ExpressiveSpring` uses the parameters of the Expressive scheme and also applies
/// to position and scale; that is why the two integrators differ and were not
/// unified (the trajectory, and therefore the pixels, would change).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StateLayer {
    /// The pointer is over the component.
    pub hovered: bool,
    /// The component is being pressed.
    pub pressed: bool,
    /// The component has keyboard focus.
    pub focused: bool,
    motion: InteractiveTransition,
    /// Opacities in use, cached from the theme in `layout`
    /// ([`Self::set_levels`]); Material 3 defaults until then.
    levels: StateLayerOpacity,
    /// Animated change between the styles of two interaction states.
    fade: StateFade,
    /// The states the component adds to hover, press and focus (selected,
    /// error, dragged).
    extra: InteractionState,
    /// The press ripple.
    ripple: Ripple,
}

impl StateLayer {
    /// Target opacity; disabled controls show no layer.
    pub fn target(&self, disabled: bool) -> f32 {
        // The focus layer follows focus-visible, like the ring.
        self.levels.interaction_dragged(
            disabled,
            self.extra.has(md3_design::app_style::StateKind::Dragged),
            self.pressed,
            self.focused && iron_engine_core::core::interaction::focus_visible(),
            self.hovered,
        )
    }

    /// The interaction state for the style by state: the states given to
    /// [`Self::set_selected`] and [`Self::set_error`], plus hovered, pressed
    /// and focus that shows, or `disabled` in their place.
    pub fn interaction(&self, disabled: bool) -> InteractionState {
        if disabled {
            return self.extra.disabled(true);
        }
        self.extra
            .hovered(self.hovered)
            .pressed(self.pressed)
            .focused(self.focused && iron_engine_core::core::interaction::focus_visible())
    }

    /// Hovered, pressed and focused now, for the
    /// [interaction events](crate::widget_kit::interaction_events::InteractionEvents).
    pub fn snapshot(&self) -> crate::widget_kit::interaction_events::InteractionSnapshot {
        crate::widget_kit::interaction_events::InteractionSnapshot::new(
            self.hovered,
            self.pressed,
            self.focused,
        )
    }

    /// Tells the style by state that the component is selected, checked or on.
    pub fn set_selected(&mut self, selected: bool) {
        self.extra = self.extra.selected(selected);
    }

    /// Tells the style by state that the component's value is invalid.
    pub fn set_error(&mut self, error: bool) {
        self.extra = self.extra.error(error);
    }

    /// Tells the style by state that the component is being dragged.
    pub fn set_dragged(&mut self, dragged: bool) {
        self.extra = self.extra.dragged(dragged);
    }

    /// Call from `layout`, next to [`Self::set_levels`]: records whether
    /// `slot` has state patches in the theme of `ctx` or on the instance,
    /// and takes the motion (the fast-effects spring, the reduced-motion
    /// fade) and the ripple of that theme, with the instance's ripple
    /// changes on top. Returns `true` when what is painted changed, so the
    /// caller repaints.
    pub fn sync_styles(
        &mut self,
        slot: StyleSlot,
        local: &StyleOverride,
        ctx: &CssContext,
        disabled: bool,
    ) -> bool {
        let cleared = self.sync_effects(ctx, local);
        let state = self.interaction(disabled);
        self.fade.sync(slot, local, ctx, || state) || cleared
    }

    /// The part of [`Self::sync_styles`] that needs no slot, for a control
    /// that has none: takes the motion and the ripple of the theme of `ctx`,
    /// with the ripple changes of `local` on top. `true` when a wave that
    /// was showing has to go.
    pub fn sync_effects(&mut self, ctx: &CssContext, local: &StyleOverride) -> bool {
        self.motion.set_motion(&ctx.motion);
        self.fade.set_motion(&ctx.motion);
        self.ripple.sync(ctx, local)
    }

    /// The press ripple of the control.
    pub fn ripple(&self) -> &Ripple {
        &self.ripple
    }

    /// Stiffness and damping ratio of the spring that fades the layer.
    pub fn spring(&self) -> (f32, f32) {
        self.motion.spring()
    }

    /// What the theme and the instance set for the state the component is in
    /// (or is moving to), for a box `height` dp tall. [`StateMix::NONE`] when
    /// neither has a state patch.
    #[inline]
    pub fn mix(
        &self,
        theme: &ThemeManager,
        slot: StyleSlot,
        local: &StyleOverride,
        height: f32,
        disabled: bool,
    ) -> StateMix {
        self.fade
            .mix(theme, slot, local, height, || self.interaction(disabled))
    }

    /// The linear state-layer color to paint: `color` at the animated
    /// opacity, with what `mix` sets for the layer on top.
    #[inline]
    pub fn layer_rgba(&self, mix: &StateMix, color: Argb) -> [f32; 4] {
        let mut rgba = mix.layer_color(color).to_linear_f32_rgba();
        rgba[3] *= mix.layer_opacity(self.opacity());
        rgba
    }

    /// Adopts the theme's central opacities (call from `layout` with
    /// `ctx.state_layers`). Returns `true` when they changed; the layer then
    /// jumps to the new target, so no animation is left pending at rest.
    pub fn set_levels(&mut self, levels: StateLayerOpacity, disabled: bool) -> bool {
        if self.levels == levels {
            return false;
        }
        self.levels = levels;
        self.motion.set_target(self.target(disabled));
        self.motion.finish();
        true
    }

    /// Opacities in use.
    pub fn levels(&self) -> StateLayerOpacity {
        self.levels
    }

    /// Updates hover/pressed/focus and the press ripple from the event. Does
    /// not consume the event; returns `true` when some visual state changed.
    pub fn track(&mut self, event: &DomEvent, rect: LayoutRect, disabled: bool) -> bool {
        let rippled = self.ripple.track(event, rect, disabled);
        let before = (self.hovered, self.pressed, self.focused);
        let inside = rect.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = false;
                self.hovered = false;
            }
            _ if disabled => {
                self.hovered = false;
                self.pressed = false;
                self.focused = false;
            }
            DomEventKind::Focus => self.focused = true,
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => self.hovered = inside,
            DomEventKind::PointerLeave => self.hovered = false,
            DomEventKind::PointerDown { .. } if inside => self.pressed = true,
            DomEventKind::PointerUp { .. } => self.pressed = false,
            DomEventKind::PointerCancel => {
                self.pressed = false;
                self.hovered = false;
            }
            _ => {}
        }
        before != (self.hovered, self.pressed, self.focused) || rippled
    }

    /// Common states + activation by a click inside or Enter/Space.
    /// Returns the response and whether the control should be activated. Disabled never
    /// activates or consumes; it only clears the visual states.
    pub fn control_event(
        &mut self,
        disabled: bool,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> (EventResponse, bool) {
        let changed_response = if self.track(event, rect, disabled) {
            EventResponse::Handled
        } else {
            EventResponse::Ignored
        };
        if disabled {
            return (changed_response, false);
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        let key = activation_key(event);
        match event.kind {
            DomEventKind::Click if inside => (EventResponse::Consumed, true),
            // A held Enter or Space activates once.
            _ if key.is_key() => (EventResponse::Consumed, key == ActivationKey::Press),
            DomEventKind::Focus | DomEventKind::Blur => (EventResponse::Handled, false),
            _ => (changed_response, false),
        }
    }

    /// Under reduced motion the layer snaps to its target instead of fading.
    pub fn set_reduced_motion(&mut self, reduced: bool, disabled: bool) {
        self.ripple.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.motion.set_reduced_motion(reduced);
        self.motion.set_target(self.target(disabled));
    }

    /// Advances the fade and the ripple by `dt` seconds; `true` while the
    /// layer is still changing (the last step of the ripple included, which
    /// still has to be painted).
    pub fn tick(&mut self, dt: f32, disabled: bool) -> bool {
        let state = (self.fade.is_styled()).then(|| self.interaction(disabled));
        let fading = self.fade.tick(|| state.unwrap_or_default(), dt);
        let ripple = self.ripple.tick(dt).repaint;
        self.tick_layer(dt, disabled) || fading || ripple
    }

    fn tick_layer(&mut self, dt: f32, disabled: bool) -> bool {
        let target = self.target(disabled);
        self.motion.set_target(target);
        let active = self.motion.tick(dt);
        // The layer is painted with an 8-bit alpha (`with_opacity`): once the
        // value rounds to the target's step and sits within one step of it,
        // the rest of the spring would only repeat the same pixels.
        let step = |opacity: f32| (255.0 * opacity.clamp(0.0, 1.0)).round() as u8;
        if active
            && step(self.motion.value()) == step(target)
            && (self.motion.value() - target).abs() < 1.0 / 255.0
        {
            self.motion.finish();
            return false;
        }
        active
    }

    /// Current animated opacity.
    pub fn opacity(&self) -> f32 {
        self.motion.value()
    }

    /// Instance with the state color already multiplied by the animated opacity,
    /// or `None` when the layer is invisible.
    pub fn instance(
        &self,
        bounds: [f32; 4],
        radius: f32,
        color: Argb,
        clip: LayoutRect,
    ) -> Option<GpuPrimitiveInstance> {
        self.layer_instance(&StateMix::NONE, bounds, radius, color, clip)
    }

    /// [`Self::instance`] with the layer color and opacity `mix` sets for the
    /// current interaction state, and the press ripple of the control, in
    /// `color` unless the theme or the instance gives it another. `bounds`
    /// is the box of the control the events were tracked on. Empty when
    /// neither the layer nor a press shows.
    pub fn styled_instance(
        &self,
        theme: &ThemeManager,
        mix: &StateMix,
        bounds: [f32; 4],
        radius: f32,
        color: Argb,
        clip: LayoutRect,
    ) -> PressPaint {
        let layer = self.layer_instance(mix, bounds, radius, color, clip);
        if !self.ripple.is_showing() {
            return PressPaint::default().after(layer);
        }
        let [x, y, width, height] = bounds;
        let rect = LayoutRect::new(x, y, width, height);
        let had_layer = layer.is_some();
        let mut wave = layer.unwrap_or_else(|| blank(bounds, radius, clip));
        // The layer rides in the fill, so the wave always fits beside it.
        let press = self
            .ripple
            .paint(theme, &mut wave, rect, mix.layer_color(color));
        press.after((had_layer || wave.ripple_tinted()).then_some(wave))
    }

    /// The layer primitive, with no ripple.
    fn layer_instance(
        &self,
        mix: &StateMix,
        bounds: [f32; 4],
        radius: f32,
        color: Argb,
        clip: LayoutRect,
    ) -> Option<GpuPrimitiveInstance> {
        let opacity = mix.layer_opacity(self.opacity());
        let color = mix.layer_color(color);
        (opacity > 0.001).then(|| GpuPrimitiveInstance {
            bg_color: with_opacity(color, opacity).to_linear_f32_rgba(),
            ..blank(bounds, radius, clip)
        })
    }

    /// Writes the press ripple into `container`, the primitive the control
    /// paints at `rect`, for a control whose state layer rides in its
    /// container; see [`Ripple::paint`] for the primitive that may come back.
    #[inline]
    pub fn paint_ripple(
        &self,
        theme: &ThemeManager,
        container: &mut GpuPrimitiveInstance,
        rect: LayoutRect,
        content: Argb,
    ) -> PressPaint {
        self.ripple.paint(theme, container, rect, content)
    }

    /// Circular 40 dp layer centered at (cx, cy), as switch and checkbox require.
    pub fn circle(
        &self,
        cx: f32,
        cy: f32,
        color: Argb,
        clip: LayoutRect,
    ) -> Option<GpuPrimitiveInstance> {
        self.instance([cx - 20.0, cy - 20.0, 40.0, 40.0], 20.0, color, clip)
    }

    /// [`Self::circle`] with the layer color and opacity `mix` sets for the
    /// current interaction state, and the press ripple of the control
    /// growing from the centre of the circle.
    pub fn styled_circle(
        &self,
        theme: &ThemeManager,
        mix: &StateMix,
        cx: f32,
        cy: f32,
        color: Argb,
        clip: LayoutRect,
    ) -> PressPaint {
        let bounds = [cx - 20.0, cy - 20.0, 40.0, 40.0];
        let layer = self.layer_instance(mix, bounds, 20.0, color, clip);
        if !self.ripple.is_showing() {
            return PressPaint::default().after(layer);
        }
        let had_layer = layer.is_some();
        let mut wave = layer.unwrap_or_else(|| blank(bounds, 20.0, clip));
        // The layer of the circle is painted by its fill, so its state
        // color is free and the wave always rides in it.
        let press = self
            .ripple
            .paint_centered(theme, &mut wave, mix.layer_color(color));
        press.after((had_layer || wave.ripple_tinted()).then_some(wave))
    }
}

/// A primitive on `bounds` that paints nothing yet.
fn blank(bounds: [f32; 4], radius: f32, clip: LayoutRect) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds,
        clip_bounds: clip.to_array(),
        corner_radii: [radius; 4],
        ..Default::default()
    }
}
