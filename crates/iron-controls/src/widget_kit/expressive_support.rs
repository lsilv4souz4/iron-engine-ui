//! Shared plumbing for the Material 3 Expressive components:
//! interaction flags with MD3 state-layer opacities, theme-derived disabled
//! colors, an Expressive spring that settles to idle and primitive builders.

use iron_engine_core::core::keyboard::vk;
use md3_design::color::Argb;
use md3_design::motion::{MotionScheme, SpringPreset, SpringSolver};
use md3_design::tokens::StateLayerOpacity;

use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

// The VK constants are re-exported from `KeyCode`, the single source
// of key codes, so the existing `match` arms keep working.
/// Virtual-key code of the Backspace key.
pub const KEY_BACKSPACE: u32 = KeyCode::Backspace.vk();
/// Virtual-key code of the Delete key.
pub const KEY_DELETE: u32 = KeyCode::Delete.vk();
/// Virtual-key code of the Enter key.
pub const KEY_ENTER: u32 = KeyCode::Enter.vk();
/// Virtual-key code of the Escape key.
pub const KEY_ESCAPE: u32 = KeyCode::Escape.vk();
pub(crate) const KEY_SPACE: u32 = KeyCode::Space.vk();
/// Virtual-key code of the Page Up key.
pub const KEY_PAGE_UP: u32 = KeyCode::PageUp.vk();
/// Virtual-key code of the Page Down key.
pub const KEY_PAGE_DOWN: u32 = KeyCode::PageDown.vk();
/// Virtual-key code of the End key.
pub const KEY_END: u32 = KeyCode::End.vk();
/// Virtual-key code of the Home key.
pub const KEY_HOME: u32 = KeyCode::Home.vk();
/// Virtual-key code of the Left arrow key.
pub const KEY_LEFT: u32 = KeyCode::ArrowLeft.vk();
/// Virtual-key code of the Up arrow key.
pub const KEY_UP: u32 = KeyCode::ArrowUp.vk();
/// Virtual-key code of the Right arrow key.
pub const KEY_RIGHT: u32 = KeyCode::ArrowRight.vk();
/// Virtual-key code of the Down arrow key.
pub const KEY_DOWN: u32 = KeyCode::ArrowDown.vk();
/// Virtual-key code of the context-menu (Apps) key, VK 93. `KeyCode` has no
/// variant for it, so the widgets that open a context menu from the keyboard
/// share this constant.
pub const KEY_CONTEXT_MENU: u32 = vk::ContextMenu;

/// Minimum interactive size required by Material 3 for every touch target.
/// Material 3 default; widgets read the theme's
/// `ComponentMetrics::touch_target` through their `UiMetrics`.
pub const MIN_TOUCH_TARGET_DP: f32 = md3_design::ComponentMetrics::MATERIAL3.touch_target;

/// The virtual-key code of a key-down event, `None` for any other event.
pub fn key_code(event: &DomEvent) -> Option<u32> {
    match event.kind {
        DomEventKind::KeyDown { key_code, .. } => Some(key_code),
        _ => None,
    }
}

/// What a key press means to a control that activates on Enter or
/// Space. The one place that reads the activation keys, so every control
/// treats a held key the same way: it activates once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActivationKey {
    /// Not Enter nor Space, or not a key press.
    None,
    /// A new press of Enter or Space: activate.
    Press,
    /// The system's automatic repeat of a held Enter or Space
    /// ([`iron_engine_core::js::events::key_is_repeat`]): take it, so it does not
    /// reach a parent, and do nothing.
    Repeat,
}

impl ActivationKey {
    /// Enter or Space, pressed now or repeating.
    pub fn is_key(self) -> bool {
        self != Self::None
    }
}

/// Reads `event` as an activation key (see [`ActivationKey`]).
pub(crate) fn activation_key(event: &DomEvent) -> ActivationKey {
    key_code(event).map_or(ActivationKey::None, activation_code)
}

/// [`activation_key`] for a key already read from a `KeyDown`
/// being dispatched (a code from `KeyCode::vk`).
pub(crate) fn activation_code(key_code: u32) -> ActivationKey {
    match key_code {
        KEY_ENTER | KEY_SPACE if iron_engine_core::js::events::key_is_repeat() => {
            ActivationKey::Repeat
        }
        KEY_ENTER | KEY_SPACE => ActivationKey::Press,
        _ => ActivationKey::None,
    }
}

/// A new press of Enter or Space (a repeat of a held key is not).
pub fn is_activation_key(event: &DomEvent) -> bool {
    activation_key(event) == ActivationKey::Press
}

/// The automatic repeat of a held Enter or Space; a control that
/// activates on them takes it and does nothing.
pub(crate) fn is_activation_repeat(event: &DomEvent) -> bool {
    activation_key(event) == ActivationKey::Repeat
}

/// Hover/press/focus flags shared by the new components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InteractionFlags {
    /// The pointer is over the component.
    pub hovered: bool,
    /// The component is being pressed.
    pub pressed: bool,
    /// The component has keyboard focus.
    pub focused: bool,
}

impl InteractionFlags {
    /// MD3 baseline state-layer opacity; disabled controls never show a state
    /// layer. Widgets call [`Self::opacity_with`] with the theme's central
    /// value; this keeps the Material 3 defaults.
    pub fn opacity(self, disabled: bool) -> f32 {
        self.opacity_with(disabled, &StateLayerOpacity::DEFAULT)
    }

    /// State-layer opacity from `levels` (the theme's
    /// `tokens().state`, or a widget's local override).
    pub fn opacity_with(self, disabled: bool, levels: &StateLayerOpacity) -> f32 {
        // The focus layer follows focus-visible, like the ring.
        levels.interaction(
            disabled,
            self.pressed,
            self.focused && iron_engine_core::core::interaction::focus_visible(),
            self.hovered,
        )
    }

    /// The interaction state for the style by state
    /// ([`StateFade`](crate::widget_kit::state_fade::StateFade)): hovered,
    /// pressed and focus that shows, or `disabled` in their place, over
    /// `base` (the selected, error and dragged states of the component).
    pub fn interaction(
        self,
        disabled: bool,
        base: md3_design::app_style::InteractionState,
    ) -> md3_design::app_style::InteractionState {
        if disabled {
            return base.disabled(true);
        }
        base.hovered(self.hovered)
            .pressed(self.pressed)
            .focused(self.focus_shown())
    }

    /// The focus ring or focus state layer this widget should paint
    /// now: focused, and the focus is visible (keyboard input; see
    /// [`iron_engine_core::core::interaction::focus_visible`]).
    pub fn focus_shown(self) -> bool {
        self.focused && iron_engine_core::core::interaction::focus_visible()
    }

    /// Hovered, pressed and focused now, for the
    /// [interaction events](crate::widget_kit::interaction_events::InteractionEvents).
    pub fn snapshot(self) -> crate::widget_kit::interaction_events::InteractionSnapshot {
        crate::widget_kit::interaction_events::InteractionSnapshot::new(
            self.hovered,
            self.pressed,
            self.focused,
        )
    }

    /// Follows the pointer and the focus without answering the event, for a
    /// component that paints none of these states and only reports them
    /// (its own handling of the event stays as it is). A release ends the
    /// press here, unlike [`Self::handle`].
    pub fn track(&mut self, event: &DomEvent, rect: LayoutRect, disabled: bool) {
        if disabled {
            *self = Self::default();
            return;
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Blur => *self = Self::default(),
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
    }

    /// Handles focus, hover and press bookkeeping. Returns `None` for events
    /// the caller must interpret itself (click, keys, pointer up).
    pub fn handle(
        &mut self,
        event: &DomEvent,
        rect: LayoutRect,
        disabled: bool,
    ) -> Option<EventResponse> {
        let inside = rect.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Blur => {
                *self = Self::default();
                Some(EventResponse::Handled)
            }
            _ if disabled => None,
            DomEventKind::Focus => {
                self.focused = true;
                Some(EventResponse::Handled)
            }
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = self.hovered;
                self.hovered = inside;
                Some(if previous != inside {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                })
            }
            DomEventKind::PointerLeave => {
                let previous = self.hovered;
                self.hovered = false;
                Some(if previous {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                })
            }
            DomEventKind::PointerDown { .. } if inside => {
                self.pressed = true;
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerCancel => {
                self.pressed = false;
                self.hovered = false;
                Some(EventResponse::Handled)
            }
            _ => None,
        }
    }
}

/// `color` with its alpha channel multiplied by `opacity` (clamped to 0..=1).
pub fn with_opacity(color: Argb, opacity: f32) -> Argb {
    let alpha = (color.a() as f32 * opacity.clamp(0.0, 1.0)).round() as u8;
    color.with_alpha(alpha)
}

/// Container color of a disabled component: `on_surface` at the disabled-container opacity.
pub fn disabled_container(on_surface: Argb) -> Argb {
    with_opacity(on_surface, StateLayerOpacity::DISABLED_CONTAINER)
}

/// Content color of a disabled component: `on_surface` at the disabled-content opacity.
pub fn disabled_content(on_surface: Argb) -> Argb {
    with_opacity(on_surface, StateLayerOpacity::DISABLED_CONTENT)
}

/// Disabled container color with the theme's central opacity.
pub fn disabled_container_with(on_surface: Argb, levels: &StateLayerOpacity) -> Argb {
    with_opacity(on_surface, levels.disabled_container)
}

/// Disabled content color with the theme's central opacity.
pub fn disabled_content_with(on_surface: Argb, levels: &StateLayerOpacity) -> Argb {
    with_opacity(on_surface, levels.disabled_content)
}

/// Linear state layer in `state_layer` (single implementation); re-exported here.
pub use crate::widget_kit::state_layer::state_layer;

/// Plain filled/stroked rounded rectangle.
pub fn shape(
    bounds: LayoutRect,
    clip: LayoutRect,
    radii: [f32; 4],
    fill: Argb,
    border: Argb,
    border_width: f32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: bounds.to_array(),
        clip_bounds: clip.to_array(),
        corner_radii: radii,
        bg_color: fill.to_linear_f32_rgba(),
        border_color: border.to_linear_f32_rgba(),
        notch_data: [
            0.0,
            0.0,
            if border.a() == 0 { 0.0 } else { border_width },
            0.0,
        ],
        ..Default::default()
    }
}

/// Keyboard focus ring around `bounds`: a stroke-only rounded rectangle in
/// the engine's ring color (`ThemeManager::focus_ring_color`),
/// `theme.focus_indicator().width` thick, with
/// the theme's radius for `corner` on every corner (`Full` is half of the
/// height of `bounds`). It has no fill, state layer or shadow, so it can be
/// pushed over content already painted.
pub fn focus_ring_instance(
    bounds: LayoutRect,
    clip: LayoutRect,
    corner: md3_design::tokens::CornerRole,
    theme: &ThemeManager,
) -> GpuPrimitiveInstance {
    let radius = theme.tokens().shape.radius(corner, bounds.height);
    focus_ring_shape(bounds, clip, [radius; 4], theme)
}

/// Keyboard focus ring around `bounds` with the given corner `radii`: the
/// engine's ring color and width, for a widget that paints its own ring on a
/// shape it knows (a title of a menu bar, an item of a menu).
pub fn focus_ring_shape(
    bounds: LayoutRect,
    clip: LayoutRect,
    radii: [f32; 4],
    theme: &ThemeManager,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: bounds.to_array(),
        clip_bounds: clip.to_array(),
        corner_radii: radii,
        border_color: theme.focus_ring_color().to_linear_f32_rgba(),
        notch_data: [0.0, 0.0, theme.focus_indicator().width, 0.0],
        ..Default::default()
    }
}

/// Distance from the vertical center of a text line down to its baseline for
/// a font of `size` dp: the widgets' usual approximation of 0.35 em
/// (`size as f32 * 0.35`). Add it to the center of the line box.
pub fn baseline_offset(size: u32) -> f32 {
    iron_engine_core::text::layout::baseline_offset(size)
}

/// Centered `width` x `height` box inside `rect`.
pub fn centered(rect: LayoutRect, width: f32, height: f32) -> LayoutRect {
    LayoutRect::new(
        rect.x + (rect.width - width) * 0.5,
        rect.y + (rect.height - height) * 0.5,
        width,
        height,
    )
}

/// Single-line label command vertically centered in `rect`, starting at `x`.
pub fn label_command(
    text: &str,
    x: f32,
    rect: LayoutRect,
    size: u32,
    color: Argb,
    clip: LayoutRect,
) -> TextDrawCommand {
    TextDrawCommand::text(
        text,
        x,
        rect.y + rect.height * 0.5 + baseline_offset(size),
        size,
        color.to_linear_f32_rgba(),
        clip.intersect(rect).to_array(),
    )
}

/// [`label_command`] in a resolved type style: size and weight.
pub fn styled_label_command(
    text: &str,
    x: f32,
    rect: LayoutRect,
    style: &iron_engine_core::core::metrics::TypeStyle,
    color: Argb,
    clip: LayoutRect,
) -> TextDrawCommand {
    label_command(text, x, rect, style.size, color, clip).with_weight(style.weight)
}

/// Width of `text` in a resolved type style.
pub fn styled_text_width(text: &str, style: &iron_engine_core::core::metrics::TypeStyle) -> f32 {
    iron_engine_core::text::layout::TextLayout::shape_styled(text, style)
        .width
        .ceil()
}

/// Spring with Material 3 Expressive parameters. It reports activity only
/// while moving, so a settled component returns to idle (`tick` false).
///
/// The spring of its preset is the one of the Expressive scheme, whatever
/// scheme the theme uses, until the theme tunes that preset
/// (`MotionSpec::with_spring`): [`Self::set_motion`], called from `layout`
/// with `ctx.motion`, then takes the tuned stiffness and damping ratio.
///
/// The classic widgets animate their state layer with `InteractiveTransition`
/// (`state_layer::StateLayer`), which uses the fast-effects spring of the
/// theme's scheme and clamps to 0..=1. The two stay separate because the
/// solvers have different trajectories and unifying them would change pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpressiveSpring {
    solver: SpringSolver,
    preset: SpringPreset,
    active: bool,
    reduced: bool,
}

/// Gives a spring solver created from `preset` the spring that preset has in
/// `motion` (the motion scheme and the springs the theme tuned). Call it from
/// `layout` with `ctx.motion`: two comparisons while the theme stays the
/// same. A spring in flight keeps its position and velocity. `true` when the
/// parameters changed.
#[inline]
pub fn sync_spring(
    solver: &mut SpringSolver,
    preset: SpringPreset,
    motion: &md3_design::MotionTokens,
) -> bool {
    let (stiffness, damping_ratio) = motion.spring(preset);
    solver.set_params(stiffness, damping_ratio)
}

impl ExpressiveSpring {
    /// A spring at rest on `initial` with the Expressive parameters of `preset`.
    pub fn new(initial: f32, preset: SpringPreset, rest_threshold: f32) -> Self {
        let mut solver = SpringSolver::new(initial, preset).with_rest_threshold(rest_threshold);
        let (stiffness, damping) = preset.params_for(MotionScheme::Expressive);
        solver.stiffness = stiffness;
        solver.damping_ratio = damping;
        Self {
            solver,
            preset,
            active: false,
            reduced: false,
        }
    }

    /// The preset the spring was created with.
    pub fn preset(&self) -> SpringPreset {
        self.preset
    }

    /// Stiffness and damping ratio in use.
    pub fn spring(&self) -> (f32, f32) {
        (self.solver.stiffness, self.solver.damping_ratio)
    }

    /// Takes the spring the theme tuned for the preset, or goes back to the
    /// Expressive one when the theme tunes none. Call it from `layout` with
    /// `ctx.motion`: while the theme stays the same it costs one test and two
    /// comparisons. A spring in flight keeps its position and velocity.
    /// `true` when the parameters changed.
    #[inline]
    pub fn set_motion(&mut self, motion: &md3_design::MotionTokens) -> bool {
        let (stiffness, damping_ratio) = motion
            .spec
            .spring(self.preset)
            .unwrap_or_else(|| self.preset.params_for(MotionScheme::Expressive));
        self.solver.set_params(stiffness, damping_ratio)
    }

    /// Under reduced motion the spring snaps to its target instead of moving.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        if reduced {
            let target = self.solver.target;
            self.snap_to(target);
        }
    }

    /// Moves the spring toward `target` (non-finite values are ignored).
    pub fn set_target(&mut self, target: f32) {
        if !target.is_finite() {
            return;
        }
        if self.reduced {
            self.snap_to(target);
        } else if (self.solver.target - target).abs() > f32::EPSILON {
            self.solver.set_target(target);
            self.active = true;
        }
    }

    /// Jumps to `target` without motion and stops the spring.
    pub fn snap_to(&mut self, target: f32) {
        if target.is_finite() {
            self.solver.position = target;
            self.solver.target = target;
            self.solver.velocity = 0.0;
            self.active = false;
        }
    }

    /// Advances the spring by `dt` seconds; `true` while it is still moving.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.active {
            return false;
        }
        if !self.solver.step(dt) {
            let target = self.solver.target;
            self.snap_to(target);
        }
        self.active
    }

    /// Current position of the spring.
    pub fn value(&self) -> f32 {
        self.solver.position
    }

    /// Still moving toward its target (a settled spring needs no `tick`).
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Target the spring moves to (what the last `set_target` accepted).
    pub fn target(&self) -> f32 {
        self.solver.target
    }
}

/// Command for the Material symbol `symbol` in place of the SVG icon, when the
/// symbol exists and the font for `style` is embedded. `None` makes the caller
/// draw the fallback SVG (web or build without the font).
#[allow(clippy::too_many_arguments)]
pub fn symbol_command(
    symbol: Option<char>,
    style: md3_icons::MaterialSymbolStyle,
    x: f32,
    y: f32,
    size: u32,
    color: [f32; 4],
    clip: [f32; 4],
) -> Option<TextDrawCommand> {
    let codepoint = symbol.filter(|_| style.is_available())?;
    Some(TextDrawCommand::symbol(
        codepoint, style, x, y, size, color, clip,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_ring_matches_the_hand_written_ring() {
        let theme = ThemeManager::default();
        let ring = LayoutRect::new(10.0, 20.0, 120.0, 40.0);
        let clip = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
        let by_hand = GpuPrimitiveInstance {
            bounds: ring.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [4.0; 4],
            border_color: theme.focus_ring_color().to_linear_f32_rgba(),
            notch_data: [0.0, 0.0, theme.focus_indicator().width, 0.0],
            ..Default::default()
        };
        assert_eq!(
            focus_ring_instance(
                ring,
                clip,
                md3_design::tokens::CornerRole::ExtraSmall,
                &theme
            ),
            by_hand
        );
        assert_eq!(by_hand.bg_color, [0.0; 4]);
    }

    #[test]
    fn baseline_offset_is_the_literal_approximation() {
        for size in [0_u32, 11, 12, 14, 16, 22, 57] {
            assert_eq!(
                baseline_offset(size).to_bits(),
                (size as f32 * 0.35).to_bits()
            );
        }
    }

    #[test]
    fn context_menu_key_is_vk_apps() {
        assert_eq!(KEY_CONTEXT_MENU, 93);
        assert_eq!(
            KeyCode::from_vk(KEY_CONTEXT_MENU),
            Some(KeyCode::ContextMenu)
        );
    }
}
