//! # Material 3 Expressive floating toolbar
//!
//! `Md3FloatingToolbar` is a floating pill of actions (horizontal or
//! vertical): a container 64 dp thick, 8 dp of padding, 4 dp
//! between actions, 48 dp actions (24 dp icon) that can be plain or
//! toggleable, and an optional FAB at the end (`with_fab`). `Standard`
//! (`surface_container`, `on_surface_variant` icons, toggle
//! selected in `secondary_container`) and `Vibrant` (`primary_container`,
//! `on_primary_container` icons, selected in `primary`) variants. Measurements come from
//! `ComponentMetrics::toolbar` (Compose's `FloatingToolbarTokens`).
//!
//! `with_expanded(false)` collapses the content with a spring, leaving only the FAB
//! (the default of the Expressive toolbar that collapses on scroll); the layout
//! size follows the spring, and `tick` returns `false` when it settles.
//!
//! One focus stop: axis arrows (left/right or up/down), Home and
//! End move; Enter/Space activate. `on_action(i)` fires for plain actions,
//! `on_toggle(i, on)` for toggleable ones, `on_fab()` for the FAB; all once per
//! user action. `set_selected` and `set_expanded` are silent.
//! `Toolbar` role; actions are `Button` with `toggled` when toggleable.

use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleNode, AccessibleOrientation,
};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::scroll_controller::{ScrollMinimize, ScrollState};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    ExpressiveSpring, InteractionFlags, KEY_DOWN, KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT, KEY_UP,
};
use super::rtl_support::{mirror_rect, mirror_rects};
use iron_controls::widget_kit::state_fade::{ItemFade, StateFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, VariantMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Toolbar orientation.
pub enum ToolbarOrientation {
    #[default]
    /// Horizontal layout.
    Horizontal,
    /// Vertical layout.
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Visual variant of the toolbar.
pub enum ToolbarVariant {
    #[default]
    /// Standard variant.
    Standard,
    /// Vibrant variant.
    Vibrant,
}

/// Toolbar action; `toggle: Some(selected)` makes it toggleable.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarAction {
    /// Action label.
    pub label: String,
    /// Action icon.
    pub icon: &'static str,
    /// Toggle state: `Some(selected)`; `None` for a plain action.
    pub toggle: Option<bool>,
    /// Indicates whether the action is disabled.
    pub disabled: bool,
}

impl ToolbarAction {
    /// Creates an action with a label and an icon.
    pub fn new(label: impl Into<String>, icon: &'static str) -> Self {
        Self {
            label: label.into(),
            icon,
            toggle: None,
            disabled: false,
        }
    }

    /// Makes the action toggleable, with the given initial state.
    pub fn toggleable(mut self, selected: bool) -> Self {
        self.toggle = Some(selected);
        self
    }

    with_disabled_builder!(
        /// Sets whether the action is disabled.
        field disabled
    );
}

type ActionCallback = Rc<dyn Fn(usize)>;
type ToggleCallback = Rc<dyn Fn(usize, bool)>;
type FabCallback = Rc<dyn Fn()>;

#[derive(Debug, Clone)]
struct Fab {
    icon: &'static str,
    label: String,
}

/// Floating toolbar.
pub struct Md3FloatingToolbar {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    metrics: UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    name: String,
    actions: Vec<ToolbarAction>,
    ids: Vec<WidgetId>,
    fab: Option<Fab>,
    fab_id: WidgetId,
    orientation: ToolbarOrientation,
    variant: ToolbarVariant,
    expanded: bool,
    /// Follows the scroll of the content, when the toolbar makes room for it.
    minimize: Option<ScrollMinimize>,
    expand: ExpressiveSpring,
    disabled: bool,
    focus: usize,
    focused: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    /// Text direction of the last layout: mirrors Left/Right.
    rtl: bool,
    on_action: Option<ActionCallback>,
    on_toggle: Option<ToggleCallback>,
    on_fab: Option<FabCallback>,
    /// Per-instance changes over the theme's `ToolbarItem` slot for the
    /// actions; its state patches also go to the FAB (slot `Fab`).
    item_style: StyleOverride,
    /// Style of the interaction state of each action; the fade follows the
    /// action under the pointer or the keyboard.
    fade: ItemFade<usize>,
    /// Style of the interaction state of the FAB (the theme's `Fab` slot).
    fab_fade: StateFade,
    /// Retained layout (the size is the style; the expansion spring marks it).
    retained: Retained,
    /// Glass on the navigation layer, read from the layout context.
    glass: bool,
}

impl std::fmt::Debug for Md3FloatingToolbar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3FloatingToolbar")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("actions", &self.actions.len())
            .field("orientation", &self.orientation)
            .field("expanded", &self.expanded)
            .finish_non_exhaustive()
    }
}

impl Md3FloatingToolbar {
    /// `name` is the toolbar's accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, actions: Vec<ToolbarAction>) -> Self {
        let focus = actions.iter().position(|a| !a.disabled).unwrap_or(0);
        Self {
            motion_seen: Default::default(),
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            name: name.into(),
            ids: actions.iter().map(|_| WidgetId::next()).collect(),
            actions,
            fab: None,
            fab_id: WidgetId::next(),
            orientation: ToolbarOrientation::Horizontal,
            variant: ToolbarVariant::Standard,
            expanded: true,
            minimize: None,
            expand: ExpressiveSpring::new(1.0, SpringPreset::DefaultSpatial, 0.002),
            disabled: false,
            focus,
            focused: false,
            hovered: None,
            pressed: None,
            rtl: false,
            on_action: None,
            on_toggle: None,
            on_fab: None,
            item_style: StyleOverride::NONE,
            fade: ItemFade::default(),
            fab_fade: StateFade::default(),
            retained: Retained::new(),
            glass: false,
        }
    }

    with_id_builder!();
    /// Per-instance style of the actions (the state patches also reach the FAB).
    pub fn item_style(&self) -> &StyleOverride {
        &self.item_style
    }
    /// Per-instance style of the actions (the state patches also reach the FAB): what it sets at rest replaces what
    /// each one paints by itself, and its state patches (hovered, pressed,
    /// focused, selected, disabled) go over the theme's `ToolbarItem` slot,
    /// for this component only.
    #[must_use]
    pub fn with_item_style(mut self, style: StyleOverride) -> Self {
        self.item_style = style;
        self
    }
    /// Changes the per-instance style of the actions (the state patches also reach the FAB) and repaints, only if it
    /// changed.
    pub fn set_item_style(&mut self, style: StyleOverride) {
        if self.item_style != style {
            self.item_style = style;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Pointer and keyboard flags of `slot` (an action, or the FAB after
    /// the actions).
    fn slot_flags(&self, slot: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(slot),
            pressed: self.pressed == Some(slot),
            focused: self.focused && self.focus == slot,
        }
    }

    /// The interaction state of action `i`; a toggle that is on is selected.
    fn action_state(&self, i: usize) -> InteractionState {
        let on = self.actions.get(i).is_some_and(|a| a.toggle == Some(true));
        self.slot_flags(i)
            .interaction(!self.slot_enabled(i), InteractionState::REST.selected(on))
    }

    /// The interaction state of the FAB.
    fn fab_state(&self) -> InteractionState {
        self.slot_flags(self.actions.len())
            .interaction(self.disabled, InteractionState::REST)
    }

    /// The slot the pointer or the keyboard is on.
    fn hot_slot(&self) -> Option<usize> {
        let focus = (self.focused && iron_engine_core::core::interaction::focus_visible())
            .then_some(self.focus);
        self.pressed.or(self.hovered).or(focus)
    }

    /// What action `i` paints in a box `height` dp tall: its own `fill` and
    /// `content`, with the theme's `ToolbarItem` slot, the instance style and
    /// the style of its interaction state on top.
    fn action_look(
        &self,
        theme: &ThemeManager,
        i: usize,
        height: f32,
        fill: Argb,
        content: Argb,
    ) -> (OwnLook, StateMix) {
        let slot = StyleSlot::ToolbarItem;
        let mix = self.fade.mix(theme, slot, &self.item_style, height, i, || {
            self.action_state(i)
        });
        let own = OwnLook::flat(fill, [height * 0.5; 4], content);
        let on = self.actions.get(i).is_some_and(|a| a.toggle == Some(true));
        let mode = VariantMode::of(!self.slot_enabled(i), on);
        (
            own.styled(theme, slot, &self.item_style, mode, height, &mix),
            mix,
        )
    }

    /// The state style of the FAB for a box `height` dp tall.
    fn fab_mix(&self, theme: &ThemeManager, height: f32) -> StateMix {
        self.fab_fade.mix(
            theme,
            StyleSlot::Fab,
            &self.item_style.states_only(),
            height,
            || self.fab_state(),
        )
    }

    /// Sets the toolbar orientation.
    pub fn with_orientation(mut self, orientation: ToolbarOrientation) -> Self {
        self.orientation = orientation;
        self.retained.mark(Dirty::ALL);
        self
    }

    /// Sets the toolbar's visual variant.
    pub fn with_variant(mut self, variant: ToolbarVariant) -> Self {
        self.variant = variant;
        self.retained.mark(Dirty::ALL);
        self
    }

    /// FAB at the end of the toolbar; `label` is the accessible name.
    pub fn with_fab(mut self, icon: &'static str, label: impl Into<String>) -> Self {
        self.fab = Some(Fab {
            icon,
            label: label.into(),
        });
        self.retained.mark(Dirty::ALL);
        self
    }

    /// Makes room while the content of `scroll` goes down (builder): the
    /// actions leave, as with `with_expanded(false)`, and return on the way up
    /// and at the top.
    #[must_use]
    pub fn with_minimize_on_scroll(mut self, scroll: &ScrollState) -> Self {
        self.minimize = Some(ScrollMinimize::new(scroll, self.retained.flags()));
        self
    }

    /// Expanded, and no scroll asks for the room.
    fn shows_actions(&self) -> bool {
        let minimized = self.minimize.as_ref().is_some_and(|m| m.is_minimized());
        self.expanded && !minimized
    }

    /// Sets whether the toolbar is expanded.
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self.expand.snap_to(if expanded { 1.0 } else { 0.0 });
        self.retained.mark(Dirty::ALL);
        self
    }

    with_disabled_builder!(
        /// Sets whether the toolbar is disabled.
        field disabled, mark Dirty::PAINT
    );

    /// Sets the callback fired when an action is triggered (receives the index).
    pub fn with_on_action(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_action = Some(Rc::new(callback));
        self
    }

    /// Sets the callback fired when an action is toggled (index and new state).
    pub fn with_on_toggle(mut self, callback: impl Fn(usize, bool) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(callback));
        self
    }

    /// Sets the callback fired by the FAB.
    pub fn with_on_fab(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_fab = Some(Rc::new(callback));
        self
    }

    /// Toolbar actions.
    pub fn actions(&self) -> &[ToolbarAction] {
        &self.actions
    }

    /// Action identifiers.
    pub fn action_ids(&self) -> &[WidgetId] {
        &self.ids
    }

    /// FAB identifier.
    pub fn fab_id(&self) -> WidgetId {
        self.fab_id
    }

    /// Indicates whether the toolbar is expanded.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Expansion progress (0 only the FAB, 1 full).
    pub fn expansion(&self) -> f32 {
        self.expand.value().clamp(0.0, 1.0)
    }

    /// Index of the focused item.
    pub fn focus_index(&self) -> usize {
        self.focus
    }

    /// Collapses or expands with a spring, without a callback.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
        self.retained.mark(Dirty::ALL);
    }

    /// Switches the state of a toggleable action, without a callback.
    pub fn set_selected(&mut self, index: usize, selected: bool) {
        if let Some(a) = self.actions.get_mut(index) {
            if a.toggle.is_some() {
                a.toggle = Some(selected);
                self.retained.mark(Dirty::PAINT);
            }
        }
    }

    fn sizes(&self) -> &md3_design::ToolbarMetrics {
        &self.metrics.components().toolbar
    }

    fn touch(&self) -> f32 {
        self.metrics.components().touch_target
    }

    fn fab_size(&self) -> f32 {
        self.metrics.components().fab_menu.fab_size
    }

    fn horizontal(&self) -> bool {
        self.orientation == ToolbarOrientation::Horizontal
    }

    /// Length of the full container.
    fn container_length(&self) -> f32 {
        let n = self.actions.len() as f32;
        let s = self.sizes();
        2.0 * s.padding + n * self.touch() + (n - 1.0).max(0.0) * s.item_space
    }

    fn thickness(&self) -> f32 {
        self.sizes()
            .height
            .max(self.touch() + 2.0 * self.sizes().padding)
    }

    /// Layout size (width, height) for the current expansion.
    pub fn size(&self) -> (f32, f32) {
        let e = self.expansion();
        let container = self.container_length() * e;
        let fab = self.fab.as_ref().map_or(0.0, |_| {
            self.fab_size()
                + if e > 0.0 {
                    self.sizes().padding * e
                } else {
                    0.0
                }
        });
        let main = container + fab;
        let cross = self.thickness().max(if self.fab.is_some() {
            self.fab_size()
        } else {
            0.0
        });
        if self.horizontal() {
            (main, cross)
        } else {
            (cross, main)
        }
    }

    /// Container, actions and FAB inside `rect`.
    fn parts(&self, rect: LayoutRect) -> (LayoutRect, Vec<LayoutRect>, Option<LayoutRect>) {
        let e = self.expansion();
        let s = *self.sizes();
        let t = self.thickness();
        let len = self.container_length() * e;
        let h = self.horizontal();
        let container = if h {
            LayoutRect::new(rect.x, rect.y + (rect.height - t) * 0.5, len, t)
        } else {
            LayoutRect::new(rect.x + (rect.width - t) * 0.5, rect.y, t, len)
        };
        let touch = self.touch();
        let items = (0..self.actions.len())
            .map(|i| {
                let offset = s.padding + i as f32 * (touch + s.item_space);
                if h {
                    LayoutRect::new(
                        container.x + offset,
                        container.y + (t - touch) * 0.5,
                        touch,
                        touch,
                    )
                } else {
                    LayoutRect::new(
                        container.x + (t - touch) * 0.5,
                        container.y + offset,
                        touch,
                        touch,
                    )
                }
            })
            .collect();
        let fab = self.fab.as_ref().map(|_| {
            let size = self.fab_size();
            let gap = s.padding * e;
            if h {
                LayoutRect::new(
                    container.x + container.width + gap,
                    rect.y + (rect.height - size) * 0.5,
                    size,
                    size,
                )
            } else {
                LayoutRect::new(
                    rect.x + (rect.width - size) * 0.5,
                    container.y + container.height + gap,
                    size,
                    size,
                )
            }
        });
        // A horizontal bar in RTL starts at the right (the FAB on the
        // left), as its arrow keys already assumed.
        let rtl = self.rtl && h;
        let mut items: Vec<LayoutRect> = items;
        mirror_rects(&mut items, rect, rtl);
        (
            mirror_rect(container, rect, rtl),
            items,
            fab.map(|r| mirror_rect(r, rect, rtl)),
        )
    }

    /// Action rectangles (already clipped by the container when collapsed).
    pub fn action_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        self.parts(rect).1
    }

    /// Rectangle of the toolbar container inside `rect`.
    pub fn container_rect(&self, rect: LayoutRect) -> LayoutRect {
        self.parts(rect).0
    }

    /// Rectangle of the FAB inside `rect`, if there is a FAB.
    pub fn fab_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        self.parts(rect).2
    }

    fn slots(&self) -> usize {
        self.actions.len() + usize::from(self.fab.is_some())
    }

    fn slot_enabled(&self, i: usize) -> bool {
        if self.disabled {
            return false;
        }
        if i < self.actions.len() {
            self.expansion() > 0.5 && self.actions.get(i).is_some_and(|a| !a.disabled)
        } else {
            self.fab.is_some()
        }
    }

    fn hit(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        let (container, items, fab) = self.parts(rect);
        if container.contains_point(x, y) {
            if let Some(i) = items.iter().position(|r| r.contains_point(x, y)) {
                return Some(i);
            }
        }
        fab.filter(|r| r.contains_point(x, y))
            .map(|_| self.actions.len())
    }

    fn activate(&mut self, slot: usize) -> EventResponse {
        if !self.slot_enabled(slot) {
            return EventResponse::Ignored;
        }
        self.focus = slot;
        if slot == self.actions.len() {
            if let Some(cb) = &self.on_fab {
                cb();
            }
            return EventResponse::Consumed;
        }
        let Some(toggle) = self.actions.get(slot).map(|a| a.toggle) else {
            return EventResponse::Ignored;
        };
        match toggle {
            Some(on) => {
                if let Some(action) = self.actions.get_mut(slot) {
                    action.toggle = Some(!on);
                }
                if let Some(cb) = &self.on_toggle {
                    cb(slot, !on);
                }
            }
            None => {
                if let Some(cb) = &self.on_action {
                    cb(slot);
                }
            }
        }
        EventResponse::Consumed
    }

    fn move_focus(&mut self, forward: bool) -> bool {
        let n = self.slots();
        let mut i = self.focus;
        for _ in 0..n {
            i = if forward {
                (i + 1) % n
            } else {
                (i + n - 1) % n
            };
            if self.slot_enabled(i) {
                self.focus = i;
                return true;
            }
        }
        false
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        slot: usize,
    ) -> (Argb, Argb) {
        // (item container, content)
        let vibrant = self.variant == ToolbarVariant::Vibrant;
        if self.disabled || self.actions.get(slot).is_some_and(|a| a.disabled) {
            return (
                Argb::TRANSPARENT,
                disabled_content_with(s.on_surface, levels),
            );
        }
        if slot == self.actions.len() {
            return if vibrant {
                (s.tertiary_container, s.on_tertiary_container)
            } else {
                (s.primary_container, s.on_primary_container)
            };
        }
        let selected = self
            .actions
            .get(slot)
            .is_some_and(|a| a.toggle == Some(true));
        match (vibrant, selected) {
            (false, false) => (Argb::TRANSPARENT, s.on_surface_variant),
            (false, true) => (s.secondary_container, s.on_secondary_container),
            (true, false) => (Argb::TRANSPARENT, s.on_primary_container),
            (true, true) => (s.primary, s.on_primary),
        }
    }

    fn container_color(&self, s: &DynamicScheme) -> Argb {
        match self.variant {
            ToolbarVariant::Standard => s.surface_container, // style-variant: toolbar variant fill
            ToolbarVariant::Vibrant => s.primary_container,
        }
    }
}

impl Widget for Md3FloatingToolbar {
    fn requires_ordered_paint(&self) -> bool {
        self.glass
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[iron_engine_core::core::widget::TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        let (container, _, _) = self.parts(rect);
        // Only the standard container turns to glass; the vibrant one keeps
        // its colour (it is an accent, not a surface).
        let glass = self.glass
            && !overlay
            && self.variant == ToolbarVariant::Standard
            && container.width > 0.5
            && container.height > 0.5;
        if glass {
            super::glass_chrome::paint_glass_chrome(&[0], clip, theme, primitives, text, out);
        } else {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let (_, items, fab) = self.parts(rect);
        if self.focus < self.actions.len() {
            return match items.get(self.focus) {
                Some(r) => iron_engine_core::core::widget::FocusRing::Shape {
                    rect: *r,
                    radii: [r.height * 0.5; 4],
                },
                None => iron_engine_core::core::widget::FocusRing::Own,
            };
        }
        match fab {
            Some(r) => iron_engine_core::core::widget::FocusRing::slot(theme, r, StyleSlot::Fab)
                .outside(theme),
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.expand.set_motion(&ctx.motion);
        self.metrics = ctx.ui_metrics;
        self.rtl = ctx.is_rtl();
        if ctx.is_glass(md3_design::StyleSlot::FloatingToolbar) != self.glass {
            self.glass = ctx.is_glass(md3_design::StyleSlot::FloatingToolbar);
            self.retained.mark(Dirty::ALL);
        }
        let fab_state = self.fab_state();
        if self
            .fade
            .sync(StyleSlot::ToolbarItem, &self.item_style, ctx)
            | self
                .fab_fade
                .sync(StyleSlot::Fab, &self.item_style.states_only(), ctx, || {
                    fab_state
                })
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let (w, h) = self.size();
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(w))
            .with_height(CssValue::Dp(h));
        style.flex_shrink = 0.0;
        // The whole size is in the style, so the memo key is fixed.
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let (container, items, fab) = self.parts(rect);
        if container.width > 0.5 && container.height > 0.5 {
            let radius = theme
                .slot(
                    StyleSlot::FloatingToolbar,
                    container.width.min(container.height),
                )
                .radii
                .to_array();
            let fill = if self.disabled {
                super::expressive_support::disabled_container_with(
                    s.on_surface,
                    &theme.state_layers(),
                )
            } else {
                self.container_color(s)
            };
            out.push(shape(container, clip, radius, fill, none, 0.0));
        }
        let inner = clip.intersect(container);
        for (i, r) in items.into_iter().enumerate() {
            if inner.is_empty() {
                break;
            }
            let (fill, content) = self.colors(s, &theme.state_layers(), i);
            let (look, mix) = self.action_look(theme, i, r.height, fill, content);
            let (border, border_width) = look.border.unwrap_or((none, 0.0));
            if look.fill.a() > 0 || border_width > 0.0 {
                let mut p = shape(r, inner, look.radii, look.fill, border, border_width);
                if look.is_raised() {
                    p = p.with_elevation(look.elevation);
                }
                out.push(p);
            }
            let opacity = mix.layer_opacity(
                self.slot_flags(i)
                    .opacity_with(!self.slot_enabled(i), &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(r, inner, look.radii, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(look.content), opacity);
                out.push(p);
            }
        }
        if let Some(r) = fab {
            let slot = self.actions.len();
            let (fill, content) = self.colors(s, &theme.state_layers(), slot);
            let fill = if self.disabled {
                super::expressive_support::disabled_container_with(
                    s.on_surface,
                    &theme.state_layers(),
                )
            } else {
                fill
            };
            // The FAB keeps its own fill and paints flat; the state style
            // of the `Fab` slot goes on top.
            let mix = self.fab_mix(theme, r.height);
            let radii = theme.slot(StyleSlot::Fab, r.height).radii.to_array();
            let look = mix.over(OwnLook::flat(fill, radii, content));
            let corner = look.radii;
            out.push(look.shape(r, clip));
            let opacity = mix.layer_opacity(
                self.slot_flags(slot)
                    .opacity_with(self.disabled, &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(r, clip, corner, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(mix.content(content)), opacity);
                out.push(p);
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let (container, items, fab) = self.parts(rect);
        let inner = clip.intersect(container);
        let icon = self.sizes().icon_size;
        for (i, r) in items.into_iter().enumerate() {
            if inner.is_empty() {
                break;
            }
            let (fill, content) = self.colors(s, &theme.state_layers(), i);
            let content = self
                .action_look(theme, i, r.height, fill, content)
                .0
                .content;
            let Some(action_icon) = self.actions.get(i).map(|a| a.icon) else {
                continue;
            };
            let b = centered(r, icon, icon);
            out.push(TextDrawCommand::icon(
                action_icon,
                b.x,
                b.y,
                icon as u32,
                content.to_linear_f32_rgba(),
                inner.to_array(),
            ));
        }
        if let (Some(r), Some(f)) = (fab, &self.fab) {
            let (_, content) = self.colors(s, &theme.state_layers(), self.actions.len());
            let content = if self.disabled {
                disabled_content_with(s.on_surface, &theme.state_layers())
            } else {
                content
            };
            let content = self.fab_mix(theme, r.height).content(content);
            let b = centered(r, icon, icon);
            out.push(TextDrawCommand::icon(
                f.icon,
                b.x,
                b.y,
                icon as u32,
                content.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover and press change the paint: marks on every event.
        self.retained.mark(Dirty::PAINT);
        let hit = self
            .hit(rect, event.client_x, event.client_y)
            .filter(|i| self.slot_enabled(*i));
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                return EventResponse::Handled;
            }
            _ if self.disabled || self.slots() == 0 => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                if previous != hit {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                self.pressed = hit;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match hit {
                Some(i) => self.activate(i),
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                let slot = if target == self.fab_id && self.fab.is_some() {
                    Some(self.actions.len())
                } else {
                    self.ids.iter().position(|id| *id == target)
                };
                match slot {
                    Some(i) if activate => self.activate(i),
                    Some(i) if self.slot_enabled(i) => {
                        self.focus = i;
                        EventResponse::Handled
                    }
                    _ => EventResponse::Ignored,
                }
            }
            _ if is_activation_key(event) => self.activate(self.focus),
            _ => {
                let (prev, next) = if self.horizontal() {
                    // In RTL the left arrow advances.
                    if self.rtl {
                        (KEY_RIGHT, KEY_LEFT)
                    } else {
                        (KEY_LEFT, KEY_RIGHT)
                    }
                } else {
                    (KEY_UP, KEY_DOWN)
                };
                let moved = match key_code(event) {
                    Some(k) if k == next => self.move_focus(true),
                    Some(k) if k == prev => self.move_focus(false),
                    Some(KEY_HOME) => {
                        self.focus = self.slots() - 1;
                        self.move_focus(true)
                    }
                    Some(KEY_END) => {
                        self.focus = 0;
                        self.move_focus(false)
                    }
                    _ => return EventResponse::Ignored,
                };
                if moved {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
        }
    }

    fn is_focusable(&self) -> bool {
        !self.disabled && (0..self.slots()).any(|i| self.slot_enabled(i))
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.expand.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.fab_fade.set_reduced_motion(reduced);
        self.expand
            .set_target(if self.shows_actions() { 1.0 } else { 0.0 });
        self.retained.mark(Dirty::ALL);
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.expand
            .set_target(if self.shows_actions() { 1.0 } else { 0.0 });
        let before = self.expand.value();
        let animating = self.expand.tick(dt);
        // The size follows the spring: each step that moves it asks for a new layout.
        if self.expand.value() != before {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let hot = if self.fade.is_styled() {
            self.hot_slot()
                .filter(|i| *i < self.actions.len() && self.slot_enabled(*i))
                .map(|i| (i, self.action_state(i)))
        } else {
            None
        };
        let fab = self.fab_fade.is_styled().then(|| self.fab_state());
        let fading =
            self.fade.tick(|| hot, dt) | self.fab_fade.tick(|| fab.unwrap_or_default(), dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        animating | fading
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Toolbar, rect)
            .with_orientation(match self.orientation {
                ToolbarOrientation::Horizontal => AccessibleOrientation::Horizontal,
                ToolbarOrientation::Vertical => AccessibleOrientation::Vertical,
            })
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        node.active_descendant = if self.focus == self.actions.len() && self.fab.is_some() {
            Some(self.fab_id)
        } else {
            self.ids.get(self.focus).copied()
        };
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let (container, items, fab) = self.parts(rect);
        let mut nodes: Vec<AccessibleNode> = Vec::new();
        if self.expansion() > 0.5 {
            for (i, r) in items.into_iter().enumerate() {
                let Some(a) = self.actions.get(i) else {
                    continue;
                };
                let Some(&id) = self.ids.get(i) else {
                    continue;
                };
                let mut node =
                    AccessibleNode::new(id, AccessibilityRole::Button, r.intersect(container))
                        .with_label(a.label.clone())
                        .with_focusable(self.slot_enabled(i))
                        .with_disabled(self.disabled || a.disabled);
                if let Some(on) = a.toggle {
                    node = node.with_toggled(on);
                }
                nodes.push(node);
            }
        }
        if let (Some(r), Some(f)) = (fab, &self.fab) {
            nodes.push(
                AccessibleNode::new(self.fab_id, AccessibilityRole::Button, r)
                    .with_label(f.label.clone())
                    .with_focusable(!self.disabled)
                    .with_disabled(self.disabled),
            );
        }
        nodes
    }
}
