//! Selectable surface with real child layout, keyboard activation and focus feedback.
use crate::prelude::*;
use iron_controls::widget_kit::interaction_events::{InteractionEvents, InteractionSnapshot};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::prop::{Bind, Prop, Watch};
use iron_engine_core::{
    core::accessibility::{AccessibilityRole, AccessibleNode},
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
};
use std::rc::Rc;

/// Observes what `selected` reads: a change wakes the host and the `tick`, without evaluating
/// `selected` on every frame. It also marks the tile, so the
/// containers above, which remember an idle subtree until something is marked, visit it.
fn watch_selected(selected: &Rc<dyn Fn() -> bool>, retained: &Retained) -> Watch {
    let read = Rc::clone(selected);
    Watch::new(move || {
        let _ = read();
    })
    .marking(retained.flags().clone(), Dirty::PAINT | Dirty::TEXT)
}

/// Selectable tile that toggles between selected and unselected when activated.
pub struct Md3SelectableTile {
    inner: FlexContainer,
    label: String,
    selected: Rc<dyn Fn() -> bool>,
    selected_watch: Watch,
    /// `selected` is the built-in "never selected" (no
    /// `with_selected_when`): nothing to watch.
    selected_fixed: bool,
    activation: Option<Rc<dyn Fn()>>,
    focused: bool,
    // The disabled state and the style are private and changed
    // through setters that mark, so the tile's paint is retained.
    disabled: bool,
    disabled_bind: Option<Bind<bool>>,
    style: FlexDivStyle,
    /// Retained layout; the tile wraps `inner`, which keeps its own record.
    retained: Retained,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// Hover and press, followed only for the interaction events (the tile
    /// paints neither).
    pointer: iron_controls::widget_kit::expressive_support::InteractionFlags,
}
impl std::fmt::Debug for Md3SelectableTile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SelectableTile")
            .field("label", &self.label)
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}
impl Md3SelectableTile {
    /// Children should be decorative (icons/text). Use a card for nested interactive controls.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(140.0))
            .with_height(CssValue::Auto)
            .with_padding_all(12.0)
            .with_gap(8.0);
        style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        style.justify_content = Some(iron_engine_core::layout::JustifyContent::Center);
        style.flex_shrink = 0.0;
        style.min_height = CssValue::Dp(120.0);
        let selected: Rc<dyn Fn() -> bool> = Rc::new(|| false);
        let retained = Retained::new();
        Self {
            inner: FlexContainer::col(),
            label: label.into(),
            selected_watch: watch_selected(&selected, &retained),
            selected_fixed: true,
            interaction: InteractionEvents::NONE,
            pointer: Default::default(),
            selected,
            activation: None,
            focused: false,
            disabled: false,
            disabled_bind: None,
            style,
            retained,
        }
    }
    with_disabled_prop_builder!(
        /// Disabled: receives neither focus nor activation. Accepts a fixed value or a
        /// reactive signal.
        bind_mark Dirty::PAINT | Dirty::TEXT, mark Dirty::PAINT | Dirty::TEXT
    );
    /// Inverse of [`with_disabled`](Self::with_disabled); accepts the same sources.
    pub fn with_enabled(self, enabled: impl Into<Prop<bool>>) -> Self {
        self.with_disabled(enabled.into().negate())
    }
    /// Desabilitado.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
    /// Disables or enables the tile (repaints it). A bound disabled source
    /// keeps writing its own value.
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            if disabled {
                self.focused = false;
            }
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }
    /// Layout style of the tile.
    pub fn style(&self) -> &FlexDivStyle {
        &self.style
    }
    /// A new layout style (lays the tile out again).
    pub fn set_layout_style(&mut self, style: FlexDivStyle) {
        if self.style != style {
            self.style = style;
            self.retained.mark(Dirty::ALL);
        }
    }
    /// The layout style to change in place; marks the tile for a new layout.
    pub fn style_mut(&mut self) -> &mut FlexDivStyle {
        self.retained.mark(Dirty::ALL);
        &mut self.style
    }
    /// Sets the layout style of the tile (builder).
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.set_layout_style(style);
        self
    }
    /// Sets the child content of the tile (builder).
    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.inner.add_child(child);
        self.retained.mark(Dirty::ALL);
        self
    }
    /// Sets the function that reports whether the tile is selected (builder).
    pub fn with_selected_when(mut self, selected: impl Fn() -> bool + 'static) -> Self {
        let selected: Rc<dyn Fn() -> bool> = Rc::new(selected);
        self.selected_watch = watch_selected(&selected, &self.retained);
        self.selected_fixed = false;
        self.selected = selected;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }
    /// Sets the callback fired when the tile is activated (builder).
    pub fn with_on_activate(mut self, callback: impl Fn() + 'static) -> Self {
        self.activation = Some(Rc::new(callback));
        self.retained.mark(Dirty::PAINT);
        self
    }
}
impl Md3SelectableTile {
    iron_controls::interaction_event_builders!(field interaction);

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        let changed = self.selected_watch.take();
        let disabled = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        let child = iron_engine_core::core::widget::tick_child(&mut self.inner, dt);
        changed || disabled || child
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        if self.disabled {
            return EventResponse::Ignored;
        }
        match e.kind {
            DomEventKind::Focus => {
                self.focused = true;
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                EventResponse::Handled
            }
            DomEventKind::Click if r.contains_point(e.client_x, e.client_y) => {
                iron_controls::widget_kit::feedback::toggle();
                if let Some(callback) = &self.activation {
                    callback();
                }
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::Enter | vk::Space,
                ..
            } => {
                // A held Enter or Space activates once; the system's
                // repeats are taken (they would reach a parent) but do nothing.
                if !iron_engine_core::js::events::key_is_repeat() {
                    iron_controls::widget_kit::feedback::toggle();
                    if let Some(callback) = &self.activation {
                        callback();
                    }
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3SelectableTile {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.inner.layout_clean()
    }
    /// Idle when nothing waits for `tick` (the `selected` watch and the
    /// disabled bind mark the tile) and the content is idle. A `selected` that
    /// reads no signal (a `Cell`, a plain flag) is never reported changed, so
    /// such a tile keeps ticking every frame, as before.
    fn tick_idle(&self) -> bool {
        self.interaction.is_idle()
            && !self.retained.flags().needs_tick()
            && (self.selected_fixed || self.selected_watch.reads_signals())
            && !self.selected_watch.is_pending()
            && !self.disabled_bind.as_ref().is_some_and(Bind::has_pending)
            && self.inner.tick_idle()
    }
    /// `disabled` and `style` change through setters that mark, and
    /// a `selected` that reads signals marks the tile through its watch. A
    /// `selected` that reads no signal (a `Cell`, a plain flag) changes with
    /// no mark, so such a tile is painted again on every frame, as before.
    fn retains_paint(&self) -> bool {
        self.selected_fixed || self.selected_watch.reads_signals()
    }
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn is_focusable(&self) -> bool {
        !self.disabled
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            rect,
            md3_design::tokens::CornerRole::Medium,
            md3_design::shape::CornerSides::All,
        )
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        self.inner.style = self.style.clone();
        let node = self.inner.laid_out(e, c);
        self.retained.flags().clear(Dirty::LAYOUT);
        node
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let selected = (self.selected)();
        let s = t.scheme();
        o.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: clip.intersect(r).to_array(),
            corner_radii: iron_controls::widget_kit::style::corners(
                t,
                md3_design::tokens::CornerRole::Medium,
                0.0,
            ),
            bg_color: if selected {
                s.secondary_container
            } else {
                s.surface_container
            }
            .to_linear_f32_rgba(),
            border_color: if self.focused {
                s.primary
            } else {
                s.outline_variant
            }
            .to_linear_f32_rgba(),
            notch_data: [0.0, 0.0, if self.focused { 2.0 } else { 0.0 }, 0.0],
            ..Default::default()
        });
    }
    fn render_overlay_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<TextDrawCommand>,
    ) {
        if (self.selected)() {
            o.push(TextDrawCommand::icon(
                md3_icons::Md3IconPaths::CHECK,
                r.x + r.width - 22.0,
                r.y + 6.0,
                16,
                t.scheme().primary.to_linear_f32_rgba(),
                c.intersect(r).to_array(),
            ));
        }
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        self.pointer.track(event, rect, self.disabled);
        let response = self.handle_event_inner(event, rect);
        self.interaction.observe(
            event,
            InteractionSnapshot::new(self.pointer.hovered, self.pointer.pressed, self.focused),
            self.disabled,
            Some(self.retained.flags()),
        );
        response
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wakeup);
        self.selected_watch.set_wake(wakeup.clone());
        Bind::wake(self.disabled_bind.as_ref(), &wakeup);
        self.inner.set_wakeup_notifier(wakeup);
    }
    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id(), AccessibilityRole::Button, r)
                .with_label(&self.label)
                .with_toggled((self.selected)())
                .with_selected((self.selected)())
                .with_focusable(!self.disabled)
                .with_focused(self.focused)
                .with_disabled(self.disabled),
        )
    }
}
