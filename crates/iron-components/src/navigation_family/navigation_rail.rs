//! # Material 3 Expressive navigation rail
//!
//! `Md3NavigationRail` has two states: collapsed (96 dp wide, icon
//! with a 56 x 32 dp indicator and the label below) and expanded (220 to 360 dp,
//! 56 dp destinations with the label beside the icon). The transition between the
//! states is a spring: the width, indicator, icon and label follow the
//! same interpolation. With `with_menu_button(true)` the rail has a
//! menu button that toggles the state; focus reaches it going up from the first
//! destination.
//!
//! With `with_compact(true)` the collapsed state keeps only icons, 56 dp
//! wide: each destination's label remains its accessible name and
//! appears as a tooltip on pointer hover or keyboard focus (beside
//! the rail, on the inner side of the window; in RTL, on the left). The
//! indicator sits 4 dp away from the edges so that the focus ring, which
//! follows it, is fully visible. The expanded state does not change.
//!
//! Measurements from `ComponentMetrics::navigation` (`NavigationRail*` tokens of
//! Compose). `surface` container; the destination colors are those of the bar.

use iron_engine_core::layout::NodeId;
use std::cell::Cell;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::Argb;
use md3_design::motion::SpringPreset;
use md3_icons::Md3IconPaths;

use crate::navigation_family::navigation_support::{
    lerp_rect, ItemGeometry, NavCore, NavDestination,
};
use iron_controls::badge::BadgeContent;
use iron_controls::widget_kit::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    styled_text_width, ExpressiveSpring, InteractionFlags, KEY_DOWN, KEY_UP,
};

type ToggleCallback = std::rc::Rc<dyn Fn(bool)>;

/// Side navigation rail.
pub struct Md3NavigationRail {
    metrics: UiMetrics,
    strings: &'static UiStrings,
    /// Widget identifier.
    pub id: WidgetId,
    menu_id: WidgetId,
    core: NavCore,
    expanded: bool,
    expand: ExpressiveSpring,
    expanded_width: Option<f32>,
    menu_button: bool,
    menu_focus: bool,
    menu_flags: InteractionFlags,
    on_expanded_change: Option<ToggleCallback>,
    /// Retained layout; the animated width enters the compared style and the
    /// spring marks LAYOUT on every step while animating.
    retained: Retained,
    /// Last reduced motion received from the layout engine.
    reduced_seen: Option<bool>,
    /// Text direction of the last layout; in RTL the expanded state
    /// places the indicator from the right edge and the label to the left of the icon.
    rtl: bool,
    /// Collapsed state with icons only (56 dp); the label becomes a tooltip.
    compact: bool,
    /// Clip of the last paint. The badges go in the top layer, whose clip is
    /// the window for the tooltip of the compact rail.
    badge_clip: Cell<LayoutRect>,
}

impl std::fmt::Debug for Md3NavigationRail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3NavigationRail")
            .field("id", &self.id)
            .field("name", &self.core.name)
            .field("selected", &self.core.selected)
            .field("expanded", &self.expanded)
            .finish_non_exhaustive()
    }
}

impl Md3NavigationRail {
    /// Creates a rail with an accessible name and destinations, collapsed by default.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, destinations: Vec<NavDestination>) -> Self {
        Self {
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            id: WidgetId::next(),
            menu_id: WidgetId::next(),
            core: NavCore::new(name, destinations),
            expanded: false,
            expand: ExpressiveSpring::new(0.0, SpringPreset::DefaultSpatial, 0.002),
            expanded_width: None,
            menu_button: false,
            menu_focus: false,
            menu_flags: InteractionFlags::default(),
            badge_clip: Cell::default(),
            on_expanded_change: None,
            retained: Retained::new(),
            reduced_seen: None,
            rtl: false,
            compact: false,
        }
    }

    /// Compact rail. Collapsed, it shows only the icons at about 56 dp
    /// wide; each destination's label remains the accessible name and
    /// appears as a tooltip on hover and keyboard focus. Each destination
    /// keeps the minimum touch target (48 dp). The expanded state (menu
    /// button) keeps the labels beside the icons.
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self.retained.mark(Dirty::ALL);
        self
    }

    /// Whether the rail is compact (icons only when collapsed).
    pub fn is_compact(&self) -> bool {
        self.compact
    }

    with_id_builder!();

    /// Explicit changes over the theme's `NavigationItem` slot for the
    /// destinations of this component.
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        &self.core.style
    }

    /// Per-instance style of the destinations: what it sets replaces the
    /// theme's value for this component only; the rest follows the theme.
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.core.style = style;
        self
    }

    /// Changes the per-instance style of the destinations and repaints, only
    /// if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if self.core.style != style {
            self.core.style = style;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Sets the initially selected destination, without a callback.
    pub fn with_selected(mut self, index: usize) -> Self {
        self.core.set_selected(index);
        self
    }

    /// Sets whether the rail starts expanded.
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self.expand.snap_to(if expanded { 1.0 } else { 0.0 });
        self
    }

    /// Width of the expanded state (clamped to 220 to 360 dp). Default: fits
    /// the widest label within that range.
    pub fn with_expanded_width(mut self, width: f32) -> Self {
        if width.is_finite() {
            self.expanded_width = Some(width);
        }
        self
    }

    /// Shows the menu button that toggles collapsed/expanded.
    pub fn with_menu_button(mut self, enabled: bool) -> Self {
        self.menu_button = enabled;
        self
    }

    with_disabled_builder!(
                /// Disables (or enables) the whole rail.
        field core.disabled
    );

    /// Largest count shown in full in the badge (minimum 1).
    pub fn with_max_badge_count(mut self, max: u32) -> Self {
        self.core.max_badge = max.max(1);
        self
    }

    /// Sets the callback invoked with the index when the user chooses a destination.
    pub fn with_on_selected(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.core.on_selected = Some(std::rc::Rc::new(callback));
        self
    }

    /// Alias of [`with_on_selected`](Self::with_on_selected) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(usize) + 'static) -> Self {
        self.with_on_selected(callback)
    }

    /// Called once each time the user toggles the menu button.
    pub fn with_on_expanded_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_expanded_change = Some(std::rc::Rc::new(callback));
        self
    }

    /// Destinations of the rail, in order.
    pub fn destinations(&self) -> &[NavDestination] {
        &self.core.destinations
    }

    /// Semantic ids of the destinations, in the same order.
    pub fn destination_ids(&self) -> &[WidgetId] {
        &self.core.ids
    }

    /// Id of the menu button.
    pub fn menu_button_id(&self) -> WidgetId {
        self.menu_id
    }

    /// Index of the selected destination.
    pub fn selected(&self) -> usize {
        self.core.selected
    }

    /// Index of the destination with keyboard focus.
    pub fn focus_index(&self) -> usize {
        self.core.focus
    }

    /// Whether the rail is expanded.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Toggles programmatically (with a spring); no callback.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
        self.retained.mark(Dirty::ALL);
    }

    /// Programmatic selection of destination `index`, without a callback.
    pub fn select(&mut self, index: usize) {
        self.core.select(index);
        self.retained.mark(Dirty::ALL);
    }

    /// Sets or removes the badge of destination `index`.
    pub fn set_badge(&mut self, index: usize, badge: Option<BadgeContent>) {
        if let Some(d) = self.core.destinations.get_mut(index) {
            d.badge = badge;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Indicator progress of destination `index` (0 to 1).
    pub fn indicator_progress(&self, index: usize) -> f32 {
        self.core.reveal(index)
    }

    /// Expansion progress (0 collapsed, 1 expanded).
    pub fn expansion(&self) -> f32 {
        self.expand.value().clamp(0.0, 1.0)
    }

    fn sizes(&self) -> &md3_design::NavigationMetrics {
        &self.metrics.components().navigation
    }

    fn label_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::LabelMedium)
    }

    /// Width of the expanded state (labels in LabelLarge, like the MD3 expanded rail).
    pub fn expanded_target_width(&self) -> f32 {
        let s = self.sizes();
        let natural = self
            .core
            .destinations
            .iter()
            .map(|d| styled_text_width(&d.label, &self.metrics.type_style(TypeRole::LabelLarge)))
            .fold(0.0_f32, f32::max)
            + (s.item_padding + s.icon_size + s.icon_label_space + s.item_padding)
            + 2.0 * s.item_padding;
        self.expanded_width
            .unwrap_or(natural)
            .clamp(s.rail_expanded_min_width, s.rail_expanded_max_width)
    }

    /// Current width (between collapsed and expanded).
    pub fn current_width(&self) -> f32 {
        let e = self.expansion();
        let a = self.collapsed_width();
        a + (self.expanded_target_width() - a) * e
    }

    /// Width of the collapsed state: 96 dp, or 56 dp in the compact rail.
    fn collapsed_width(&self) -> f32 {
        if self.compact {
            self.metrics.components().rail_compact.width
        } else {
            self.sizes().rail_width
        }
    }

    fn collapsed_item_height(&self) -> f32 {
        let s = self.sizes();
        if self.compact {
            // Without a label below: the destination height, at least the touch target.
            return s.item_height.max(self.metrics.components().touch_target);
        }
        (s.bar_indicator_height
            + s.bar_icon_label_space
            + self.metrics.type_style(TypeRole::LabelMedium).line_height
            + 2.0 * self.metrics.padding(6.0))
        .max(s.item_height + 8.0)
    }

    fn menu_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if !self.menu_button {
            return None;
        }
        let s = self.sizes();
        let touch = self.metrics.components().touch_target;
        let c0 = rect.x + self.collapsed_width() * 0.5;
        let c1 = rect.x + s.item_padding * 2.0 + s.icon_size * 0.5;
        let cx = c0 + (c1 - c0) * self.expansion();
        Some(LayoutRect::new(
            cx - touch * 0.5,
            rect.y + self.metrics.padding(8.0),
            touch,
            touch,
        ))
    }

    fn content_top(&self, rect: LayoutRect) -> f32 {
        match self.menu_rect(rect) {
            Some(m) => m.y + m.height + self.metrics.padding(8.0),
            None => rect.y + self.sizes().rail_top_space,
        }
    }

    pub(crate) fn geometry(&self, rect: LayoutRect) -> Vec<ItemGeometry> {
        let s = *self.sizes();
        let e = self.expansion();
        let h0 = self.collapsed_item_height();
        let h1 = s.item_height;
        let h = h0 + (h1 - h0) * e;
        let line = self.label_style().line_height;
        let top = self.content_top(rect);
        let icon = s.icon_size;
        (0..self.core.destinations.len())
            .filter_map(|i| {
                let y = top + i as f32 * (h + s.rail_item_space);
                // Collapsed: full column, 56x32 indicator, label below.
                let item0 = LayoutRect::new(rect.x, y, self.collapsed_width(), h);
                let total = s.bar_indicator_height + s.bar_icon_label_space + line;
                let ind0 = if self.compact {
                    // Only the indicator, centered, with slack for the focus ring.
                    let w = (self.metrics.components().rail_compact.width
                        - 2.0 * self.metrics.components().rail_compact.indicator_inset)
                        .min(s.bar_indicator_width);
                    LayoutRect::new(
                        item0.x + (self.metrics.components().rail_compact.width - w) * 0.5,
                        y + (h - s.bar_indicator_height) * 0.5,
                        w,
                        s.bar_indicator_height,
                    )
                } else {
                    LayoutRect::new(
                        item0.x + (s.rail_width - s.bar_indicator_width) * 0.5,
                        y + (h - total) * 0.5,
                        s.bar_indicator_width,
                        s.bar_indicator_height,
                    )
                };
                let lw =
                    styled_text_width(&self.core.destinations.get(i)?.label, &self.label_style())
                        .min(s.rail_width);
                let row0 = LayoutRect::new(
                    item0.x,
                    ind0.y + ind0.height + s.bar_icon_label_space,
                    s.rail_width,
                    line,
                );
                let label_x0 = item0.x + (s.rail_width - lw) * 0.5;
                // Expanded: full-width pill with icon and label in the row.
                let w1 = self.expanded_target_width();
                let item1_w = w1 - 2.0 * s.item_padding;
                // In RTL the expanded pill starts at the right edge.
                let item1_x = if self.rtl {
                    rect.x + rect.width - s.item_padding - item1_w
                } else {
                    rect.x + s.item_padding
                };
                let item1 = LayoutRect::new(item1_x, y, item1_w, h);
                let icon1_x = if self.rtl {
                    item1.x + item1.width - s.item_padding - icon
                } else {
                    item1.x + s.item_padding
                };
                let icon1 = LayoutRect::new(icon1_x, y + (h - icon) * 0.5, icon, icon);
                let label_x1 = if self.rtl {
                    // Label to the left of the icon, aligned to its spacing.
                    let lw = styled_text_width(
                        &self.core.destinations.get(i)?.label,
                        &self.label_style(),
                    );
                    icon1.x - s.icon_label_space - lw
                } else {
                    icon1.x + icon + s.icon_label_space
                };
                let icon0 = centered(ind0, icon, icon);
                let item = lerp_rect(item0, item1, e);
                let width = self.current_width();
                let item = LayoutRect::new(item.x, item.y, item.width.min(width), item.height);
                // The collapsed compact rail paints no label (it becomes a tooltip); the
                // label returns beside the icon in the second half of the expansion.
                let label = if !self.compact {
                    Some((
                        label_x0 + (label_x1 - label_x0) * e,
                        lerp_rect(row0, item1, e),
                    ))
                } else if e > 0.5 {
                    Some((label_x1, item1))
                } else {
                    None
                };
                Some(ItemGeometry {
                    item,
                    indicator: lerp_rect(ind0, item1, e),
                    icon: lerp_rect(icon0, icon1, e),
                    label,
                })
            })
            .collect()
    }

    /// Rectangles of the rail items, for rectangle `rect`.
    pub fn item_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        self.geometry(rect).into_iter().map(|g| g.item).collect()
    }

    /// Rectangle of the menu button, if present.
    pub fn menu_button_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        self.menu_rect(rect)
    }

    fn toggle_by_user(&mut self) -> EventResponse {
        self.expanded = !self.expanded;
        if let Some(cb) = &self.on_expanded_change {
            cb(self.expanded);
        }
        EventResponse::Consumed
    }

    fn first_enabled(&self) -> Option<usize> {
        self.core.destinations.iter().position(|d| !d.disabled)
    }

    /// Tooltip with the label of the destination under the pointer (or, without a pointer,
    /// of the keyboard-focused destination), only in the collapsed compact rail. It sits
    /// beside the rail, centered on the destination: on the right in LTR, on the left
    /// in RTL, inside `clip`.
    pub fn visible_tooltip(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
    ) -> Option<iron_controls::menus::menu::Md3Tooltip> {
        if !self.compact || self.core.disabled || self.expansion() >= 0.5 {
            return None;
        }
        let focused = (self.core.focused && !self.menu_focus).then_some(self.core.focus);
        let index = self.core.hovered.or(focused)?;
        let item = self.geometry(rect).get(index)?.item;
        let mut tip =
            iron_controls::menus::menu::Md3Tooltip::new(&self.core.destinations.get(index)?.label);
        tip.set_ui_metrics(self.metrics);
        let mut tip = tip.with_max_width(clip.width);
        let b = tip.bounds();
        let x = if self.rtl {
            rect.x - self.metrics.components().rail_compact.tooltip_gap - b.width
        } else {
            rect.x + rect.width + self.metrics.components().rail_compact.tooltip_gap
        }
        .clamp(clip.x, (clip.x + clip.width - b.width).max(clip.x));
        let y = (item.y + (item.height - b.height) * 0.5)
            .clamp(clip.y, (clip.y + clip.height - b.height).max(clip.y));
        tip.show_at(x, y);
        Some(tip)
    }
}

impl Widget for Md3NavigationRail {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_leaf!(retained);

    fn overlay_uses_window_viewport(&self) -> bool {
        self.compact
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.core.has_badge() {
            let (geos, inner) = (self.geometry(rect), self.badge_clip.get().intersect(rect));
            self.core
                .paint_badges(&geos, inner, theme, self.metrics, out);
        }
        if let Some(tip) = self.visible_tooltip(rect, clip) {
            tip.render(tip.bounds(), clip, theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.core.has_badge() {
            let (geos, inner) = (self.geometry(rect), self.badge_clip.get().intersect(rect));
            self.core
                .paint_badge_text(&geos, inner, theme, self.metrics, out);
        }
        if let Some(tip) = self.visible_tooltip(rect, clip) {
            tip.render_text(tip.bounds(), clip, theme, out);
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.expand.set_motion(&ctx.motion);
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if self.core.sync_style(ctx) {
            self.retained.mark(Dirty::PAINT);
        }
        let rtl = ctx.is_rtl();
        if rtl != self.rtl {
            self.rtl = rtl;
            self.core.rtl_labels = rtl;
            self.retained.mark(Dirty::ALL);
        }
        if let Some(reduced) = engine.reduced_motion {
            if self.reduced_seen != Some(reduced) {
                self.reduced_seen = Some(reduced);
                self.set_reduced_motion(reduced);
            }
        }
        let n = self.core.destinations.len() as f32;
        let min_height = self.content_top(LayoutRect::new(0.0, 0.0, 0.0, 0.0))
            + n * (self.collapsed_item_height() + self.sizes().rail_item_space);
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(self.current_width()))
            .with_height(CssValue::Percent(100.0));
        style.min_height = CssValue::Dp(min_height);
        style.flex_shrink = 0.0;
        let key = 0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        out.push(shape(
            rect,
            clip,
            [0.0; 4],
            s.surface,
            Argb::TRANSPARENT,
            0.0,
        ));
        let inner = clip.intersect(rect);
        self.badge_clip.set(clip);
        if let Some(m) = self.menu_rect(rect) {
            let flags = InteractionFlags {
                focused: self.menu_focus && self.core.focused,
                ..self.menu_flags
            };
            let opacity = flags.opacity_with(self.core.disabled, &theme.state_layers());
            if opacity > 0.0 {
                let mut p = shape(
                    m,
                    inner,
                    [m.height * 0.5; 4],
                    Argb::TRANSPARENT,
                    Argb::TRANSPARENT,
                    0.0,
                );
                p.state_color = state_layer(s.on_surface_variant, opacity);
                out.push(p);
            }
        }
        self.core.paint(&self.geometry(rect), inner, theme, out);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let inner = clip.intersect(rect);
        if let Some(m) = self.menu_rect(rect) {
            let color = if self.core.disabled {
                disabled_content_with(s.on_surface, &theme.state_layers())
            } else {
                s.on_surface_variant
            };
            let icon = centered(m, 24.0, 24.0);
            out.push(TextDrawCommand::icon(
                Md3IconPaths::MENU,
                icon.x,
                icon.y,
                24,
                color.to_linear_f32_rgba(),
                inner.to_array(),
            ));
        }
        let active = if self.expansion() > 0.5 {
            s.on_secondary_container
        } else {
            s.secondary
        };
        self.core.paint_text(
            &self.geometry(rect),
            inner,
            theme,
            active,
            self.sizes().icon_size,
            if self.expansion() > 0.5 {
                self.metrics.type_style(TypeRole::LabelLarge)
            } else {
                self.label_style()
            },
            out,
        );
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Events change button/hover/focus state: repaint (layout does not read this).
        self.retained.mark(Dirty::PAINT);
        let menu = self.menu_rect(rect);
        let over_menu = menu.is_some_and(|m| m.contains_point(event.client_x, event.client_y));
        // Menu button: pointer.
        match event.kind {
            DomEventKind::Blur => {
                self.menu_flags = InteractionFlags::default();
                self.menu_focus = false;
            }
            _ if self.core.disabled => return EventResponse::Ignored,
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } if menu.is_some() => {
                let previous = std::mem::replace(&mut self.menu_flags.hovered, over_menu);
                if over_menu {
                    self.core.hovered = None;
                    return if previous {
                        EventResponse::Ignored
                    } else {
                        EventResponse::Handled
                    };
                }
            }
            DomEventKind::PointerLeave => self.menu_flags = InteractionFlags::default(),
            DomEventKind::PointerDown { .. } if over_menu => {
                self.menu_flags.pressed = true;
                return EventResponse::Consumed;
            }
            DomEventKind::PointerUp { .. } if self.menu_flags.pressed => {
                self.menu_flags.pressed = false;
                return EventResponse::Consumed;
            }
            DomEventKind::PointerCancel => self.menu_flags = InteractionFlags::default(),
            DomEventKind::Click if over_menu => return self.toggle_by_user(),
            DomEventKind::AccessibilityItem { target, activate } if target == self.menu_id => {
                return if activate {
                    self.toggle_by_user()
                } else {
                    self.menu_focus = true;
                    EventResponse::Handled
                };
            }
            _ => {}
        }
        // Keyboard on the menu button.
        if self.menu_focus {
            if is_activation_key(event) {
                return self.toggle_by_user();
            }
            match key_code(event) {
                Some(KEY_DOWN) => {
                    self.menu_focus = false;
                    if let Some(i) = self.first_enabled() {
                        self.core.focus = i;
                    }
                    return EventResponse::Consumed;
                }
                Some(KEY_UP) => return EventResponse::Consumed,
                _ => {}
            }
        } else if self.menu_button
            && key_code(event) == Some(KEY_UP)
            && !self.core.disabled
            && self.first_enabled() == Some(self.core.focus)
        {
            self.menu_focus = true;
            return EventResponse::Consumed;
        }
        let rects = self.item_rects(rect);
        let response = self
            .core
            .handle(event, &rects, KEY_UP, KEY_DOWN)
            .unwrap_or(EventResponse::Ignored);
        if matches!(event.kind, DomEventKind::Focus) {
            self.menu_focus = false;
        }
        response
    }

    fn is_focusable(&self) -> bool {
        self.core.is_focusable() || (self.menu_button && !self.core.disabled)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        if self.menu_focus {
            if let Some(m) = self.menu_rect(rect) {
                return iron_engine_core::core::widget::FocusRing::role(
                    theme,
                    m,
                    md3_design::tokens::CornerRole::Full,
                    md3_design::shape::CornerSides::All,
                );
            }
        }
        match self.core.focus_indicator(&self.geometry(rect)) {
            Some((shape, radii)) => {
                iron_engine_core::core::widget::FocusRing::Shape { rect: shape, radii }
            }
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.core.set_reduced_motion(reduced);
        self.expand.set_reduced_motion(reduced);
        self.expand
            .set_target(if self.expanded { 1.0 } else { 0.0 });
        self.retained.mark(Dirty::ALL);
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.expand
            .set_target(if self.expanded { 1.0 } else { 0.0 });
        let expanding = self.expand.tick(dt);
        if expanding {
            // Width and indicator follow the spring: each step redoes the layout.
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let active = self.core.tick(dt);
        if self.core.fading {
            self.retained.mark(Dirty::PAINT);
        }
        active | expanding
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = self.core.node(self.id, rect).with_expanded(self.expanded);
        if self.menu_focus {
            node.active_descendant = Some(self.menu_id);
        }
        node.is_focusable = self.is_focusable();
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes = Vec::new();
        if let Some(m) = self.menu_rect(rect) {
            nodes.push(
                AccessibleNode::new(self.menu_id, AccessibilityRole::Button, m)
                    .within(rect)
                    .with_label(self.strings.menu)
                    .with_expanded(self.expanded)
                    .with_focusable(!self.core.disabled)
                    .with_disabled(self.core.disabled),
            );
        }
        nodes.extend(
            self.core
                .virtual_nodes_in(&self.geometry(rect), rect, self.strings),
        );
        nodes
    }
}
