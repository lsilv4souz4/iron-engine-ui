//! # Common MD3 state layer
//!
//! Hover, focus and pressed shared by switch, checkbox, chip, FAB and
//! the MDI window buttons. Opacity follows `StateLayerOpacity` (8/10/10 %) and is
//! animated by [`InteractiveTransition`], which respects reduced motion.

use md3_design::color::Argb;
use md3_design::tokens::StateLayerOpacity;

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

/// State layer of the classic MD3 widgets (switch, checkbox, chip, FAB).
///
/// Not to be confused with [`expressive_support::state_layer`](iron_controls::widget_kit::expressive_support::state_layer),
/// which only multiplies the opacity into the linear color. This struct tracks
/// hover/focus/pressed and animates the opacity with [`InteractiveTransition`]
/// (fast-effects curve of the standard scheme, opacity clamped to 0..=1).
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
}

impl StateLayer {
    /// Target opacity; disabled controls show no layer.
    pub fn target(&self, disabled: bool) -> f32 {
        // The focus layer follows focus-visible, like the ring.
        self.levels.interaction(
            disabled,
            self.pressed,
            self.focused && iron_engine_core::core::interaction::focus_visible(),
            self.hovered,
        )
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

    /// Updates hover/pressed/focus from the event. Does not consume the
    /// event; returns `true` when some visual state changed.
    pub fn track(&mut self, event: &DomEvent, rect: LayoutRect, disabled: bool) -> bool {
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
        before != (self.hovered, self.pressed, self.focused)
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
        self.motion.set_reduced_motion(reduced);
        self.motion.set_target(self.target(disabled));
    }

    /// Advances the fade by `dt` seconds; `true` while the layer is still changing.
    pub fn tick(&mut self, dt: f32, disabled: bool) -> bool {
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
        let opacity = self.opacity();
        (opacity > 0.001).then(|| GpuPrimitiveInstance {
            bounds,
            clip_bounds: clip.to_array(),
            corner_radii: [radius; 4],
            bg_color: with_opacity(color, opacity).to_linear_f32_rgba(),
            ..Default::default()
        })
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
}
