//! # Material 3 radio button and radio group
//!
//! `Md3RadioButton` standalone (optionally bound to a `RadioGroupController`)
//! and `Md3RadioGroup`, composed, with single selection and arrow-key navigation within
//! the group (focus stays on the group and the active item is exposed as the active
//! descendant, as in ARIA radiogroup).

use iron_controls::widget_kit::interaction_events::InteractionEvents;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use iron_controls::widget_kit::state_fade::{ItemFade, StateFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::Elevation;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::graph;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::reactive::DisposableSubscription;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    disabled_content_with, is_activation_key, shape, state_layer, styled_label_command,
    styled_text_width, ExpressiveSpring, InteractionFlags,
};
use super::group_support::radio_roving_target;

use md3_design::RadioMetrics;

/// Shared single-selection state for radio buttons of one group (UI thread).
///
/// The selection is a graph `Signal<Option<usize>>` owned by the
/// controller (freed with its last clone). Radios wake the host through a
/// [`Bind`] on it; `selected_signal` lets computeds and props follow it.
#[derive(Clone)]
pub struct RadioGroupController {
    state: Rc<GroupState>,
}
struct GroupState {
    selected: graph::Signal<Option<usize>>,
    /// "is radio `i` selected?" per radio, so a change wakes only
    /// the radio that turned off and the one that turned on.
    selector: graph::Selector<Option<usize>>,
    /// Radios bound to the group, for arrow-key navigation
    /// among them (weak: a dropped radio disappears on its own).
    members: RefCell<Vec<Weak<RadioMember>>>,
}

/// What a radio of the group exposes to its siblings for the arrow keys.
struct RadioMember {
    index: usize,
    id: Cell<WidgetId>,
    disabled: Cell<bool>,
    on_select: RefCell<Option<Rc<dyn Fn()>>>,
}
impl Drop for GroupState {
    fn drop(&mut self) {
        self.selected.dispose();
    }
}
impl std::fmt::Debug for RadioGroupController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RadioGroupController")
            .field("selected", &self.selected())
            .finish()
    }
}

impl Default for RadioGroupController {
    fn default() -> Self {
        Self::new(None)
    }
}

impl RadioGroupController {
    /// Creates a group with the initial selection `selected` (or none).
    pub fn new(selected: Option<usize>) -> Self {
        let selected = graph::Signal::new_unscoped(selected);
        Self {
            state: Rc::new(GroupState {
                selected,
                selector: graph::Selector::new(move || selected.get()),
                members: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Selected index. Inside a computed or effect this records the dependency.
    pub fn selected(&self) -> Option<usize> {
        self.state.selected.get()
    }

    /// The selection as a graph signal. Write through [`select`](Self::select).
    pub fn selected_signal(&self) -> graph::Signal<Option<usize>> {
        self.state.selected
    }

    /// Programmatic selection; notifies bound widgets (and wakes the host)
    /// only when the value changes.
    pub fn select(&self, index: Option<usize>) {
        self.state.selected.set(index);
    }

    /// Callback after each real change, until the subscription is dropped.
    pub fn subscribe_disposable(&self, callback: impl Fn() + 'static) -> DisposableSubscription {
        let selected = self.state.selected;
        let scope = graph::Scope::new();
        scope.run(|| {
            graph::watch(move || selected.get(), move |_, _| callback());
        });
        DisposableSubscription::from_guard(scope)
    }

    fn follow(&self) -> Bind<Option<usize>> {
        Bind::new(Prop::Signal(self.state.selected))
    }

    /// Wakes only when radio `index` becomes or stops being the selected one.
    fn follow_member(&self, index: usize) -> Bind<bool> {
        Bind::new(Prop::Signal(self.state.selector.signal_for(&Some(index))))
    }

    fn register(&self, member: &Rc<RadioMember>) {
        let mut members = self.state.members.borrow_mut();
        members.retain(|m| m.strong_count() > 0);
        members.push(Rc::downgrade(member));
    }

    /// Live radios of the group, in index order.
    fn live_members(&self) -> Vec<Rc<RadioMember>> {
        let mut members: Vec<Rc<RadioMember>> = self
            .state
            .members
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        members.sort_by_key(|m| m.index);
        members
    }
}

fn radio_colors(
    s: &DynamicScheme,
    levels: &md3_design::tokens::StateLayerOpacity,
    selected: bool,
    disabled: bool,
    invalid: bool,
) -> (Argb, Argb) {
    // (ring/dot, label)
    if disabled {
        (
            disabled_content_with(s.on_surface, levels),
            disabled_content_with(s.on_surface, levels),
        )
    } else if invalid {
        (s.error, s.on_surface)
    } else if selected {
        (s.primary, s.on_surface)
    } else {
        (s.on_surface_variant, s.on_surface)
    }
}

/// Paints one radio (state layer, ring, dot) centered at the left 48 dp of `row`.
#[allow(clippy::too_many_arguments)]
/// Circular state layer (40 dp) of a radio in `row`; shared by paint and focus ring.
fn radio_state_layer(row: LayoutRect, touch: f32, m: RadioMetrics) -> LayoutRect {
    let cx = row.x + touch * 0.5;
    let cy = row.y + row.height * 0.5;
    LayoutRect::new(
        cx - m.state_layer * 0.5,
        cy - m.state_layer * 0.5,
        m.state_layer,
        m.state_layer,
    )
}

/// Paints one radio in `row`. `(row, touch)`, `(selected, disabled, invalid)`,
/// `(dot_progress, state_opacity)` and `(style, mix)` are grouped to keep the
/// argument count low. `mix` is the style of the radio's interaction state
/// over the theme's `Radio` slot: its fill and border are the ring's, its
/// content color is the dot's.
fn paint_radio(
    (row, touch, m): (LayoutRect, f32, RadioMetrics),
    clip: LayoutRect,
    theme: &ThemeManager,
    (selected, disabled, invalid): (bool, bool, bool),
    (dot_progress, state_opacity): (f32, f32),
    (style, mix): (&StyleOverride, &StateMix),
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    let s = theme.scheme();
    let (color, _) = radio_colors(s, &theme.state_layers(), selected, disabled, invalid);
    let cx = row.x + touch * 0.5;
    let cy = row.y + row.height * 0.5;
    let state_opacity = mix.layer_opacity(state_opacity);
    if state_opacity > 0.0 {
        let layer = radio_state_layer(row, touch, m);
        let mut p = shape(
            layer,
            clip,
            [m.state_layer * 0.5; 4],
            Argb::TRANSPARENT,
            Argb::TRANSPARENT,
            0.0,
        );
        p.state_color = state_layer(
            mix.layer_color(if invalid && !disabled {
                s.error
            } else if selected {
                s.primary
            } else {
                s.on_surface
            }),
            state_opacity,
        );
        out.push(p);
    }
    let ring = LayoutRect::new(cx - m.ring * 0.5, cy - m.ring * 0.5, m.ring, m.ring);
    let look = OwnLook {
        fill: Argb::TRANSPARENT,
        border: Some((color, m.outline_width)),
        elevation: Elevation::Level0,
        radii: [m.ring * 0.5; 4],
        content: color,
    }
    .styled(
        theme,
        StyleSlot::Radio,
        style,
        VariantMode::of(disabled, selected || invalid),
        m.ring,
        mix,
    );
    let (outline, width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
    let mut ring_shape = shape(ring, clip, look.radii, look.fill, outline, width);
    if look.elevation != Elevation::Level0 {
        ring_shape = ring_shape.with_elevation(look.elevation);
    }
    out.push(ring_shape);
    let color = look.content;
    let dot = m.dot * dot_progress.clamp(0.0, 1.2);
    if dot > 0.05 {
        let r = LayoutRect::new(cx - dot * 0.5, cy - dot * 0.5, dot, dot);
        out.push(shape(
            r,
            clip,
            [dot * 0.5; 4],
            color,
            Argb::TRANSPARENT,
            0.0,
        ));
    }
}

/// Single radio button with an optional visible label.
pub struct Md3RadioButton {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    /// Text shown next to the radio; it is also the accessible name.
    pub label: String,
    /// Whether the radio is disabled.
    pub disabled: bool,
    selected: bool,
    group: Option<(RadioGroupController, usize)>,
    /// Registration in the group for the arrow keys (only with `in_group`).
    member: Option<Rc<RadioMember>>,
    on_select: Option<Rc<dyn Fn()>>,
    flags: InteractionFlags,
    dot: ExpressiveSpring,
    state_motion: iron_engine_core::core::animation::InteractiveTransition,
    /// Central state-layer opacities, cached from the theme in `layout`.
    state_layers: md3_design::tokens::StateLayerOpacity,
    /// Follows the group's selection (wake only). Through the
    /// group's selector, so only this radio's own answer wakes it.
    group_bind: Option<Bind<bool>>,
    /// Reactive sources (None = fixed); `selected_bind` is two-way.
    selected_bind: Option<Bind<bool>>,
    disabled_bind: Option<Bind<bool>>,
    label_bind: Option<Bind<String>>,
    /// Per-instance changes over the theme's `Radio` slot.
    style: StyleOverride,
    /// Style of the current interaction state, and the change between states.
    fade: StateFade,
    /// Retained layout and tick scheduling state.
    retained: Retained,
    reduced_motion: bool,
    /// Text direction of the last layout: mirrors Left/Right in the group.
    rtl: bool,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: iron_controls::widget_kit::autofocus::Autofocus,
}

impl std::fmt::Debug for Md3RadioButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3RadioButton")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("selected", &self.is_selected())
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3RadioButton {
    /// `label` is drawn next to the radio and is its accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<Prop<String>>) -> Self {
        let retained = Retained::new();
        let (label, label_bind) = label.into().into_parts();
        let label_bind =
            label_bind.map(|b| b.marking(retained.handle(), Dirty::LAYOUT | Dirty::PAINT));
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            label,
            label_bind,
            retained,
            reduced_motion: false,
            rtl: false,
            disabled: false,
            selected: false,
            group: None,
            member: None,
            on_select: None,
            flags: InteractionFlags::default(),
            interaction: InteractionEvents::NONE,
            autofocus: iron_controls::widget_kit::autofocus::Autofocus::NONE,
            dot: ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.001),
            state_motion: Default::default(),
            state_layers: md3_design::tokens::StateLayerOpacity::DEFAULT,
            group_bind: None,
            selected_bind: None,
            disabled_bind: None,
            style: StyleOverride::NONE,
            fade: StateFade::default(),
        }
    }

    with_id_builder!();
    iron_controls::autofocus!(builders field autofocus);
    iron_controls::style_override_builders!();

    /// The interaction state the style follows.
    fn interaction_state(&self) -> InteractionState {
        self.flags.interaction(
            self.disabled,
            InteractionState::REST.selected(self.is_selected()),
        )
    }

    /// Standalone selected state: a bool, or a graph signal/computed (a
    /// writable signal also receives the user's selection).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected(mut self, selected: impl Into<Prop<bool>>) -> Self {
        let (selected, bind) = selected.into().into_parts();
        self.selected = selected;
        self.selected_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self.dot.snap_to(if selected { 1.0 } else { 0.0 });
        self
    }

    /// Binds this radio to `index` of a shared group; selection then lives
    /// in the controller and selecting one radio unselects the others.
    /// Arrow keys then rove between the radios of the group like in
    /// `Md3RadioGroup`: Down/Right next, Up/Left previous (wrapping, skipping
    /// disabled radios), Home/End the ends; the move selects and takes focus.
    pub fn in_group(mut self, controller: &RadioGroupController, index: usize) -> Self {
        self.group = Some((controller.clone(), index));
        let member = Rc::new(RadioMember {
            index,
            id: Cell::new(self.id),
            disabled: Cell::new(self.disabled),
            on_select: RefCell::new(self.on_select.clone()),
        });
        controller.register(&member);
        self.member = Some(member);
        // When this radio is selected or unselected its dot moves: the bind
        // marks it for the scheduler. Other radios' changes do not wake it.
        self.group_bind = Some(
            controller
                .follow_member(index)
                .marking(self.retained.handle(), Dirty::PAINT),
        );
        self.dot.snap_to(if self.is_selected() { 1.0 } else { 0.0 });
        self
    }

    /// Disables (or enables) the radio, with a fixed or reactive value.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        let (disabled, bind) = disabled.into().into_parts();
        self.disabled = disabled;
        self.disabled_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self.publish_member();
        self
    }

    /// Keeps what the group's siblings see of this radio (ID and disabled state).
    fn publish_member(&self) {
        if let Some(member) = &self.member {
            member.id.set(self.id);
            member.disabled.set(self.disabled);
        }
    }

    /// Arrow keys within the group (same rule as `Md3RadioGroup`).
    fn rove(&mut self, event: &DomEvent) -> EventResponse {
        let Some((controller, index)) = self.group.clone() else {
            return EventResponse::Ignored;
        };
        self.publish_member();
        let members = controller.live_members();
        let Some(current) = members.iter().position(|m| m.index == index) else {
            return EventResponse::Ignored;
        };
        let Some(target) = radio_roving_target(event, current, members.len(), self.rtl, |i| {
            members.get(i).is_some_and(|m| !m.disabled.get())
        }) else {
            return EventResponse::Ignored;
        };
        let Some(member) = members.get(target) else {
            return EventResponse::Ignored;
        };
        if member.index != index {
            iron_engine_core::core::interaction::request_focus(member.id.get());
        }
        if controller.selected() != Some(member.index) {
            controller.select(Some(member.index));
            let callback = member.on_select.borrow().clone();
            if let Some(cb) = callback {
                cb();
            }
        }
        self.retained.mark(Dirty::PAINT);
        EventResponse::Consumed
    }

    /// Applies pending changes of reactive properties; true when something changed.
    fn sync_props(&mut self) -> bool {
        // The group selection is read live from the controller; just drain.
        if let Some(bind) = &self.group_bind {
            let _ = bind.take();
        }
        let mut changed = Bind::sync(self.selected_bind.as_ref(), &mut self.selected);
        changed |= Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        changed |= Bind::sync(self.label_bind.as_ref(), &mut self.label);
        self.publish_member();
        changed
    }

    /// Fires once when the user selects this (previously unselected) radio,
    /// also when an arrow key on a sibling of its group moves here.
    pub fn with_on_select(mut self, callback: impl Fn() + 'static) -> Self {
        let callback: Rc<dyn Fn()> = Rc::new(callback);
        if let Some(member) = &self.member {
            *member.on_select.borrow_mut() = Some(callback.clone());
        }
        self.on_select = Some(callback);
        self
    }

    /// Whether this radio is selected (inside the group, reads the controller).
    pub fn is_selected(&self) -> bool {
        match &self.group {
            Some((controller, index)) => controller.selected() == Some(*index),
            None => self.selected,
        }
    }

    /// Programmatic change; does not invoke `on_select`.
    pub fn set_selected(&mut self, selected: bool) {
        self.retained.mark(Dirty::PAINT);
        match &self.group {
            Some((controller, index)) => {
                if selected {
                    controller.select(Some(*index));
                } else if controller.selected() == Some(*index) {
                    controller.select(None);
                }
            }
            None => {
                self.selected = selected;
                if let Some(bind) = &self.selected_bind {
                    bind.write(selected);
                }
            }
        }
    }

    fn select_by_user(&mut self) {
        if self.is_selected() {
            return;
        }
        iron_controls::widget_kit::feedback::toggle();
        self.set_selected(true);
        if let Some(cb) = &self.on_select {
            cb();
        }
    }
}

impl Md3RadioButton {
    iron_controls::interaction_event_builders!(field interaction);

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        self.retained.mark(Dirty::PAINT);
        let reactive = self.sync_props();
        self.dot
            .set_target(if self.is_selected() { 1.0 } else { 0.0 });
        self.state_motion
            .set_target(self.flags.opacity_with(self.disabled, &self.state_layers));
        let dot = self.dot.tick(dt);
        let state = self.state_motion.tick(dt);
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        reactive || dot || state || fading
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if let Some(response) = self.flags.handle(event, rect, self.disabled) {
            return response;
        }
        if self.disabled {
            return EventResponse::Ignored;
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerUp { .. } if self.flags.pressed => {
                self.flags.pressed = false;
                EventResponse::Consumed
            }
            DomEventKind::Click if inside => {
                self.select_by_user();
                EventResponse::Consumed
            }
            _ if is_activation_key(event) => {
                self.select_by_user();
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { .. } => self.rove(event),
            _ => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3RadioButton {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_controls::interactive_leaf!(retained, interaction);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.group_bind.as_ref(), &wake);
        Bind::wake(self.selected_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        // The springs of the theme (and of a `ThemeScope`).
        self.dot.set_motion(&ctx.motion);
        self.sync_props();
        self.metrics = ctx.ui_metrics;
        self.rtl = ctx.is_rtl();
        // The theme's central state-layer opacities.
        if self.state_layers != ctx.state_layers {
            self.state_layers = ctx.state_layers;
            self.state_motion
                .set_target(self.flags.opacity_with(self.disabled, &self.state_layers));
            self.state_motion.finish();
            self.retained.mark(Dirty::PAINT);
        }
        let state = self.interaction_state();
        if self.fade.sync(StyleSlot::Radio, &self.style, ctx, || state) {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            if reduced != self.reduced_motion {
                self.set_reduced_motion(reduced);
            }
        }
        let label = self.metrics.type_style(TypeRole::BodyMedium);
        let label_w = if self.label.is_empty() {
            0.0
        } else {
            self.metrics.components().radio.label_gap
                + styled_text_width(&self.label, &label)
                + self.metrics.components().radio.trailing_padding
        };
        let height = self
            .metrics
            .components()
            .touch_target
            .max(label.line_height + 8.0);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(
                self.metrics.components().touch_target + label_w,
            ))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        // Width follows the label text; the style carries it.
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
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let mix = self.fade.mix(
            theme,
            StyleSlot::Radio,
            &self.style,
            self.metrics.components().radio.ring,
            || self.interaction_state(),
        );
        paint_radio(
            (
                rect,
                self.metrics.components().touch_target,
                self.metrics.components().radio,
            ),
            clip,
            theme,
            (self.is_selected(), self.disabled, false),
            (self.dot.value(), self.state_motion.value()),
            (&self.style, &mix),
            instances,
        );
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.label.is_empty() {
            return;
        }
        let (_, color) = radio_colors(
            theme.scheme(),
            &theme.state_layers(),
            self.is_selected(),
            self.disabled,
            false,
        );
        let label = self.metrics.type_style(TypeRole::BodyMedium);
        out.push(styled_label_command(
            &self.label,
            rect.x
                + self.metrics.components().touch_target
                + self.metrics.components().radio.label_gap,
            rect,
            &label,
            color,
            clip,
        ));
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        self.interaction.observe(
            event,
            self.flags.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    iron_controls::autofocus!(widget field autofocus);

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focus ring is the circular state layer of the radio.
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            radio_state_layer(
                rect,
                self.metrics.components().touch_target,
                self.metrics.components().radio,
            ),
            md3_design::tokens::CornerRole::Full,
            md3_design::shape::CornerSides::All,
        )
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = reduced;
        self.dot.set_reduced_motion(reduced);
        self.state_motion.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let selected = self.is_selected();
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::RadioButton, rect)
            .with_label(self.label.clone())
            .with_toggled(selected)
            .with_focusable(!self.disabled)
            .with_focused(self.flags.focused && !self.disabled)
            .with_disabled(self.disabled);
        node.selected = Some(selected);
        Some(node)
    }
}

/// Vertical radio group: one focus stop, arrows move and select (wrapping),
/// Home/End jump to the ends. `on_change` fires once per user change.
pub struct Md3RadioGroup {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget identifier of the group.
    pub id: WidgetId,
    /// Accessible name of the group.
    pub name: String,
    /// Visible labels of the options, in order.
    pub options: Vec<String>,
    /// Whether the group is disabled.
    pub disabled: bool,
    controller: RadioGroupController,
    option_ids: Vec<WidgetId>,
    dots: Vec<ExpressiveSpring>,
    focus_index: usize,
    focused: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    on_change: Option<Rc<dyn Fn(usize)>>,
    /// Follows the selection and marks the paint (the dots move).
    follow: Bind<Option<usize>>,
    /// Text direction of the last layout: mirrors Left/Right.
    rtl: bool,
    reduced_motion: Option<bool>,
    /// Per-instance changes over the theme's `Radio` slot, for every option.
    style: StyleOverride,
    /// Style of each option's interaction state; the fade follows the option
    /// that is hovered, pressed or focused.
    items_fade: ItemFade<usize>,
    /// The error, the required flag and the supporting text of the whole
    /// group (a line under the options).
    status: iron_controls::widget_kit::field_status::FieldStatus,
    /// Retained layout and tick scheduling state. The public fields
    /// of a mounted group are only reached through `downcast_mut`, which
    /// marks everything.
    retained: Retained,
}

impl Md3RadioGroup {
    /// Key of the public fields the group draws (`options`, `disabled`),
    /// so a direct write after mount leaves its layout unclean (see
    /// `Retained::note_fields`).
    fn fields_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.options.hash(&mut hasher);
        self.disabled.hash(&mut hasher);
        hasher.finish()
    }
}

impl std::fmt::Debug for Md3RadioGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3RadioGroup")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("options", &self.options)
            .field("selected", &self.selected())
            .field("focus_index", &self.focus_index)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3RadioGroup {
    /// `name` is the group's accessible name; `options` are the visible labels.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new<S: Into<String>>(
        name: impl Into<String>,
        options: impl IntoIterator<Item = S>,
        controller: RadioGroupController,
    ) -> Self {
        let options: Vec<String> = options.into_iter().map(Into::into).collect();
        let selected = controller.selected();
        let retained = Retained::new();
        let follow = controller.follow().marking(retained.handle(), Dirty::PAINT);
        let dots = (0..options.len())
            .map(|i| {
                ExpressiveSpring::new(
                    if selected == Some(i) { 1.0 } else { 0.0 },
                    SpringPreset::FastSpatial,
                    0.001,
                )
            })
            .collect();
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            name: name.into(),
            option_ids: options.iter().map(|_| WidgetId::next()).collect(),
            focus_index: selected.unwrap_or(0),
            options,
            disabled: false,
            controller,
            dots,
            focused: false,
            hovered: None,
            pressed: None,
            on_change: None,
            follow,
            rtl: false,
            reduced_motion: None,
            style: StyleOverride::NONE,
            items_fade: ItemFade::default(),
            status: iron_controls::widget_kit::field_status::FieldStatus::new(),
            retained,
        }
    }

    with_id_builder!();
    iron_controls::style_override_builders!();
    iron_controls::field_status_builders!(field status, retained retained);

    with_disabled_builder!(
        /// Disables (or enables) the group.
        field disabled
    );

    /// Hover, press and focus of option `index`.
    fn option_flags(&self, index: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(index),
            pressed: self.pressed == Some(index),
            focused: self.focused && self.focus_index == index,
        }
    }

    /// The interaction state the style of option `index` follows.
    fn option_state(&self, index: usize) -> InteractionState {
        self.status.state(self.option_flags(index).interaction(
            self.disabled,
            InteractionState::REST.selected(self.selected() == Some(index)),
        ))
    }

    /// The option that is pressed, hovered or shows the focus, with its state.
    fn hot_option(&self) -> Option<(usize, InteractionState)> {
        if self.disabled {
            return None;
        }
        let focus = InteractionFlags {
            focused: self.focused,
            ..InteractionFlags::default()
        }
        .focus_shown();
        let index = self
            .pressed
            .or(self.hovered)
            .or(focus.then_some(self.focus_index))?;
        Some((index, self.option_state(index)))
    }

    /// Sets the callback invoked with the index when the user changes the selection.
    pub fn with_on_change(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Shared selection controller of the group.
    pub fn controller(&self) -> &RadioGroupController {
        &self.controller
    }

    /// Selected index, if any and within the options.
    pub fn selected(&self) -> Option<usize> {
        self.controller
            .selected()
            .filter(|i| *i < self.options.len())
    }

    /// Index whose row has keyboard focus inside the group.
    pub fn focus_index(&self) -> usize {
        self.focus_index
    }

    /// Stable semantic IDs of the options (virtual accessibility nodes).
    pub fn option_ids(&self) -> &[WidgetId] {
        &self.option_ids
    }

    /// Height of each option row, in dp.
    pub fn row_height(&self) -> f32 {
        self.metrics
            .components()
            .touch_target
            .max(self.metrics.type_style(TypeRole::BodyMedium).line_height + 8.0)
    }

    /// Rectangle of option `index` within `rect`.
    pub fn option_rect(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let h = self.row_height();
        LayoutRect::new(rect.x, rect.y + index as f32 * h, rect.width, h)
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        (0..self.options.len()).find(|i| self.option_rect(rect, *i).contains_point(x, y))
    }

    fn select_by_user(&mut self, index: usize) -> EventResponse {
        if index >= self.options.len() {
            return EventResponse::Ignored;
        }
        self.focus_index = index;
        if self.selected() != Some(index) {
            iron_controls::widget_kit::feedback::toggle();
            self.controller.select(Some(index));
            if let Some(cb) = &self.on_change {
                cb(index);
            }
        }
        EventResponse::Consumed
    }

    /// What the paint reads besides the selection and the dots: a change
    /// made by an event marks the paint.
    fn paint_key(&self) -> (bool, usize, Option<usize>, Option<usize>) {
        (self.focused, self.focus_index, self.hovered, self.pressed)
    }

    fn handle(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let hit = self.index_at(rect, event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                return EventResponse::Handled;
            }
            _ if self.disabled || self.options.is_empty() => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                self.focus_index = self.selected().unwrap_or(0);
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
                Some(i) => self.select_by_user(i),
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                match self.option_ids.iter().position(|id| *id == target) {
                    Some(i) if activate => self.select_by_user(i),
                    Some(i) => {
                        self.focus_index = i;
                        EventResponse::Handled
                    }
                    None => EventResponse::Ignored,
                }
            }
            _ if is_activation_key(event) => self.select_by_user(self.focus_index),
            // Same rule as `Md3RadioButton` in a group (options always enabled).
            _ => match radio_roving_target(
                event,
                self.focus_index,
                self.options.len(),
                self.rtl,
                |_| true,
            ) {
                Some(next) => self.select_by_user(next),
                None => EventResponse::Ignored,
            },
        }
    }

    fn state_opacity(&self, index: usize, levels: &md3_design::tokens::StateLayerOpacity) -> f32 {
        self.option_flags(index).opacity_with(self.disabled, levels)
    }
}

impl Widget for Md3RadioGroup {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained, fields = fields_key);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.status.set_wake(&wake);
        self.follow.set_wake(wake);
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        for spring in &mut self.dots {
            spring.set_motion(&ctx.motion);
        }
        // The public fields this layout draws (a direct write is seen).
        let key = self.fields_key();
        let _ = self.retained.note_fields(key);
        self.metrics = ctx.ui_metrics;
        self.status.sync();
        self.rtl = ctx.is_rtl();
        if self.items_fade.sync(StyleSlot::Radio, &self.style, ctx) {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            if self.reduced_motion != Some(reduced) {
                self.set_reduced_motion(reduced);
            }
        }
        let label = self.metrics.type_style(TypeRole::BodyMedium);
        let label_w = self
            .options
            .iter()
            .map(|o| styled_text_width(o, &label))
            .fold(0.0, f32::max);
        let mut width = self.metrics.components().touch_target
            + self.metrics.components().radio.label_gap
            + label_w
            + self.metrics.components().radio.trailing_padding;
        // The line under the options is not narrower than its text: a short
        // list of options does not wrap the message into a column.
        if let Some(text) = self.status.support_text() {
            let line = self.metrics.type_style(TypeRole::BodySmall);
            let inset = iron_controls::widget_kit::field_status::SUPPORT_INSET;
            width = width.max(styled_text_width(text, &line).ceil() + inset * 2.0);
        }
        let height = self.row_height() * self.options.len() as f32
            + self.status.row_height(self.metrics, width);
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        // The size follows the options and the metrics; the style carries it.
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
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let selected = self.selected();
        let invalid = self.status.is_invalid();
        for i in 0..self.options.len() {
            let mix = self.items_fade.mix(
                theme,
                StyleSlot::Radio,
                &self.style,
                self.metrics.components().radio.ring,
                i,
                || self.option_state(i),
            );
            paint_radio(
                (
                    self.option_rect(rect, i),
                    self.metrics.components().touch_target,
                    self.metrics.components().radio,
                ),
                clip,
                theme,
                (selected == Some(i), self.disabled, invalid),
                (
                    self.dots.get(i).map_or(0.0, ExpressiveSpring::value),
                    self.state_opacity(i, &theme.state_layers()),
                ),
                (&self.style, &mix),
                instances,
            );
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let selected = self.selected();
        if !self.status.is_empty() {
            self.status.paint_row(
                self.metrics,
                rect,
                rect.y + self.row_height() * self.options.len() as f32,
                clip,
                theme,
                self.disabled,
                self.rtl,
                out,
            );
        }
        let label = self.metrics.type_style(TypeRole::BodyMedium);
        for (i, option) in self.options.iter().enumerate() {
            let row = self.option_rect(rect, i);
            let (_, color) = radio_colors(
                theme.scheme(),
                &theme.state_layers(),
                selected == Some(i),
                self.disabled,
                self.status.is_invalid(),
            );
            out.push(styled_label_command(
                option,
                row.x
                    + self.metrics.components().touch_target
                    + self.metrics.components().radio.label_gap,
                row,
                &label,
                color,
                clip,
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // An event that changes what the paint reads marks it, also
        // one answered `Ignored`.
        let before = self.paint_key();
        let response = self.handle(event, rect);
        if self.paint_key() != before {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled && !self.options.is_empty()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focused option's circular state layer.
        let row = self.option_rect(rect, self.focus_index);
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            radio_state_layer(
                row,
                self.metrics.components().touch_target,
                self.metrics.components().radio,
            ),
            md3_design::tokens::CornerRole::Full,
            md3_design::shape::CornerSides::All,
        )
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = Some(reduced);
        for dot in &mut self.dots {
            dot.set_reduced_motion(reduced);
        }
        self.items_fade.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        // The selection is read live from the controller; just drain.
        let _ = self.follow.take();
        let selected = self.selected();
        let mut active = false;
        if self.status.sync() {
            self.retained
                .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
            active = true;
        }
        for (i, dot) in self.dots.iter_mut().enumerate() {
            dot.set_target(if selected == Some(i) { 1.0 } else { 0.0 });
            active |= dot.tick(dt);
        }
        let hot = if self.items_fade.is_styled() {
            self.hot_option()
        } else {
            None
        };
        if self.items_fade.tick(|| hot, dt) {
            self.retained.mark(Dirty::PAINT);
            active = true;
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::RadioGroup, rect)
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        node = self.status.annotate(node);
        node.active_descendant = self.option_ids.get(self.focus_index).copied();
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let selected = self.selected();
        self.options
            .iter()
            .enumerate()
            .filter_map(|(i, label)| {
                let option_id = self.option_ids.get(i).copied()?;
                let checked = selected == Some(i);
                let mut node = AccessibleNode::new(
                    option_id,
                    AccessibilityRole::RadioButton,
                    self.option_rect(rect, i),
                )
                .with_label(label.clone())
                .with_toggled(checked)
                .with_position(i + 1, self.options.len())
                .with_focusable(!self.disabled)
                .with_disabled(self.disabled);
                node.selected = Some(checked);
                Some(node)
            })
            .collect()
    }
}
