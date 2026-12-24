//! # Material 3 Expressive navigation bar
//!
//! `Md3NavigationBar` shows three to five destinations. Measurements from the
//! Compose tokens (`NavigationBarTokens`, `NavigationBarVerticalItemTokens`,
//! `NavigationBarHorizontalItemTokens`), read from
//! `ComponentMetrics::navigation`: short bar of 64 dp (tall: 80 dp),
//! 56 x 32 dp indicator with the label 4 dp below, or, with the icon beside
//! the label, an indicator 40 dp tall. `surface_container` container,
//! `secondary_container` indicator that grows from the center by spring,
//! active icon `on_secondary_container`, active label `secondary`, inactive ones
//! `on_surface_variant`.
//!
//! One focus stop: arrows move focus between enabled destinations, Home and
//! End go to the ends, Enter/Space select. `Navigation` role with
//! `Button` destinations (`selected`); the badge goes into the destination's description.

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::animation::SpringTrack;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::scroll_controller::{ScrollMinimize, ScrollState};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::navigation_family::navigation_support::{ItemGeometry, NavCore, NavDestination};
use iron_controls::badge::BadgeContent;
use iron_controls::widget_kit::expressive_support::{
    centered, shape, styled_text_width, KEY_LEFT, KEY_RIGHT,
};
use iron_controls::widget_kit::held_lens::HeldLens;
use md3_design::motion::SpringPreset;

/// Arrangement of the icon and label of each destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationBarStyle {
    /// Icon above the label; destinations of equal width.
    #[default]
    IconTop,
    /// Icon beside the label; destinations sized to the content, centered.
    IconStart,
}

/// Bottom navigation bar.
pub struct Md3NavigationBar {
    metrics: UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    core: NavCore,
    style: NavigationBarStyle,
    tall: bool,
    /// Retained layout (the bar is a single node; the animation marks TICK/PAINT).
    retained: Retained,
    /// Last reduced motion received from the layout engine.
    reduced_seen: Option<bool>,
    /// Text direction of the last layout; in RTL the destinations are
    /// mirrored (the first on the right) and the arrows swap direction.
    rtl: bool,
    /// Glass on the navigation layer, read from the layout context.
    glass: bool,
    /// The lens over the indicator on its way to another destination: where
    /// it left from, how far it is and the lens.
    travel: (usize, SpringTrack),
    lens: HeldLens,
    /// Selected destination in the last tick.
    was_selected: Option<usize>,
    reduced: bool,
    /// Follows the scroll of the content, when the bar makes room for it.
    minimize: Option<ScrollMinimize>,
}

impl std::fmt::Debug for Md3NavigationBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3NavigationBar")
            .field("id", &self.id)
            .field("name", &self.core.name)
            .field("selected", &self.core.selected)
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

impl Md3NavigationBar {
    /// `name` is the accessible name of the navigation region.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, destinations: Vec<NavDestination>) -> Self {
        Self {
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            core: NavCore::new(name, destinations),
            style: NavigationBarStyle::default(),
            tall: false,
            retained: Retained::new(),
            reduced_seen: None,
            rtl: false,
            glass: false,
            travel: (0, SpringTrack::new(1.0, SpringPreset::DefaultSpatial)),
            lens: HeldLens::default(),
            was_selected: None,
            reduced: false,
            minimize: None,
        }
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

    /// Sets the visual style of the bar.
    pub fn with_bar_style(mut self, style: NavigationBarStyle) -> Self {
        self.style = style;
        self
    }

    /// Tall bar (80 dp) instead of the short one (64 dp).
    pub fn with_tall(mut self, tall: bool) -> Self {
        self.tall = tall;
        self
    }

    /// Makes room while the content of `scroll` goes down (builder): the
    /// labels leave and the bar shrinks to the touch target of the theme. It
    /// returns on the way up and at the top.
    #[must_use]
    pub fn with_minimize_on_scroll(mut self, scroll: &ScrollState) -> Self {
        self.minimize = Some(ScrollMinimize::new(scroll, self.retained.flags()));
        self
    }

    /// How small the bar is: 0 full, 1 minimized.
    pub fn minimized(&self) -> f32 {
        self.minimize.as_ref().map_or(0.0, ScrollMinimize::value)
    }

    with_disabled_builder!(
                /// Disables (or enables) the whole bar.
        field core.disabled
    );

    /// Largest count shown in full in the badge (default 999).
    pub fn with_max_badge_count(mut self, max: u32) -> Self {
        self.core.max_badge = max.max(1);
        self
    }

    /// Called once per destination change made by the user.
    pub fn with_on_selected(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.core.on_selected = Some(std::rc::Rc::new(callback));
        self
    }

    /// Alias of [`with_on_selected`](Self::with_on_selected) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(usize) + 'static) -> Self {
        self.with_on_selected(callback)
    }

    /// Destinations of the bar, in order.
    pub fn destinations(&self) -> &[NavDestination] {
        &self.core.destinations
    }

    /// Semantic ids of the destinations, in the same order.
    pub fn destination_ids(&self) -> &[WidgetId] {
        &self.core.ids
    }

    /// Index of the selected destination.
    pub fn selected(&self) -> usize {
        self.core.selected
    }

    /// Index of the destination with keyboard focus.
    pub fn focus_index(&self) -> usize {
        self.core.focus
    }

    /// Programmatic selection: animates the indicator and does not call the callback.
    pub fn select(&mut self, index: usize) {
        self.core.select(index);
        self.retained.mark(Dirty::ALL);
    }

    /// Replaces the badge of a destination; `None` removes it. Silent.
    pub fn set_badge(&mut self, index: usize, badge: Option<BadgeContent>) {
        if let Some(d) = self.core.destinations.get_mut(index) {
            d.badge = badge;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Progress (0 to 1) of the destination's indicator.
    pub fn indicator_progress(&self, index: usize) -> f32 {
        self.core.reveal(index)
    }

    fn sizes(&self) -> &md3_design::NavigationMetrics {
        &self.metrics.components().navigation
    }

    fn label_line(&self) -> f32 {
        self.metrics.type_style(TypeRole::LabelMedium).line_height
    }

    /// Height of the bar: the token or, with enlarged text, the content.
    pub fn bar_height(&self) -> f32 {
        let token = if self.tall {
            self.sizes().bar_tall_height
        } else {
            self.sizes().bar_height
        };
        let content = match self.style {
            NavigationBarStyle::IconTop => {
                self.sizes().bar_indicator_height
                    + self.sizes().bar_icon_label_space
                    + self.label_line()
            }
            NavigationBarStyle::IconStart => self.sizes().bar_horizontal_indicator_height,
        };
        let full = token.max(content + 2.0 * self.metrics.padding(6.0));
        let item = match self.style {
            NavigationBarStyle::IconTop => self.sizes().bar_indicator_height,
            NavigationBarStyle::IconStart => self.sizes().bar_horizontal_indicator_height,
        };
        let small = self.metrics.components().touch_target.max(item);
        full + (small.min(full) - full) * self.minimized()
    }

    fn label_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::LabelMedium)
    }

    /// Width of each destination with the icon beside the whole label.
    fn icon_start_widths(&self) -> Vec<f32> {
        let sizes = self.sizes();
        self.core
            .destinations
            .iter()
            .map(|d| {
                sizes.bar_horizontal_indicator_padding * 2.0
                    + sizes.icon_size
                    + sizes.icon_label_space
                    + styled_text_width(&d.label, &self.label_style())
            })
            .collect()
    }

    /// The arrangement painted in `rect`: a bar too narrow for its labels
    /// beside the icons puts them under the icons, as Material 3 does in a
    /// compact window. A bar that shrinks on scroll keeps the arrangement it
    /// was given.
    fn style_in(&self, rect: LayoutRect) -> NavigationBarStyle {
        if self.style == NavigationBarStyle::IconTop || self.minimize.is_some() {
            return self.style;
        }
        let sizes = self.sizes();
        let widths = self.icon_start_widths();
        let beside = widths.iter().sum::<f32>()
            + sizes.icon_label_space * widths.len().saturating_sub(1) as f32;
        let stacked = sizes.bar_indicator_height + sizes.bar_icon_label_space + self.label_line();
        if beside > rect.width && stacked <= rect.height {
            NavigationBarStyle::IconTop
        } else {
            self.style
        }
    }

    /// Geometry of the destinations for the box `rect`.
    pub(crate) fn geometry(&self, rect: LayoutRect) -> Vec<ItemGeometry> {
        let n = self.core.destinations.len();
        if n == 0 {
            return Vec::new();
        }
        let sizes = *self.sizes();
        let icon = sizes.icon_size;
        match self.style_in(rect) {
            NavigationBarStyle::IconTop => {
                let w = rect.width / n as f32;
                let label = sizes.bar_icon_label_space + self.label_line();
                let total = sizes.bar_indicator_height + label * (1.0 - self.minimized());
                let top = rect.y + (rect.height - total) * 0.5;
                (0..n)
                    .filter_map(|i| {
                        // In RTL the first destination sits on the right.
                        let slot = if self.rtl { n - 1 - i } else { i };
                        let item =
                            LayoutRect::new(rect.x + w * slot as f32, rect.y, w, rect.height);
                        let indicator = LayoutRect::new(
                            item.x + (w - sizes.bar_indicator_width) * 0.5,
                            top,
                            sizes.bar_indicator_width,
                            sizes.bar_indicator_height,
                        );
                        let row = LayoutRect::new(
                            item.x,
                            top + sizes.bar_indicator_height + sizes.bar_icon_label_space,
                            w,
                            self.label_line(),
                        );
                        let label = &self.core.destinations.get(i)?.label;
                        let lw = styled_text_width(label, &self.label_style()).min(w);
                        Some(ItemGeometry {
                            item,
                            indicator,
                            icon: centered(indicator, icon, icon),
                            label: Some((item.x + (w - lw) * 0.5, row)),
                        })
                    })
                    .collect()
            }
            NavigationBarStyle::IconStart => {
                let pad = sizes.bar_horizontal_indicator_padding;
                let widths = self.icon_start_widths();
                let gap = sizes.icon_label_space;
                let total: f32 = widths.iter().sum::<f32>() + gap * (n - 1) as f32;
                let scale = if total > rect.width {
                    rect.width / total
                } else {
                    1.0
                };
                let mut x = rect.x + (rect.width - total * scale) * 0.5;
                let xs: Vec<f32> = widths
                    .iter()
                    .map(|w| {
                        let at = x;
                        x += w * scale + gap * scale;
                        at
                    })
                    .collect();
                let rtl = self.rtl;
                (0..n)
                    .filter_map(|i| {
                        let w = *widths.get(i)? * scale;
                        let x_at = *xs.get(i)?;
                        // RTL mirrors the item's position on the axis of `rect`.
                        let item_x = if rtl {
                            2.0 * rect.x + rect.width - x_at - w
                        } else {
                            x_at
                        };
                        let item = LayoutRect::new(item_x, rect.y, w, rect.height);
                        let indicator = centered(item, w, sizes.bar_horizontal_indicator_height);
                        let icon_y = indicator.y + (indicator.height - icon) * 0.5;
                        let (icon_box, label_x) = if rtl {
                            // Icon on the right, label to its left.
                            let icon_box = LayoutRect::new(
                                indicator.x + indicator.width - pad - icon,
                                icon_y,
                                icon,
                                icon,
                            );
                            let lw = styled_text_width(
                                &self.core.destinations.get(i)?.label,
                                &self.label_style(),
                            );
                            let label_x = icon_box.x - sizes.icon_label_space - lw;
                            (icon_box, label_x)
                        } else {
                            let icon_box = LayoutRect::new(indicator.x + pad, icon_y, icon, icon);
                            (icon_box, icon_box.x + icon + sizes.icon_label_space)
                        };
                        Some(ItemGeometry {
                            item,
                            indicator,
                            icon: icon_box,
                            label: Some((label_x, indicator)),
                        })
                    })
                    .collect()
            }
        }
    }

    /// Hit areas of the destinations.
    pub fn item_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        self.geometry(rect).into_iter().map(|g| g.item).collect()
    }

    /// Indicator (at full size) of a destination.
    pub fn indicator_rect(&self, rect: LayoutRect, index: usize) -> Option<LayoutRect> {
        self.geometry(rect).get(index).map(|g| g.indicator)
    }

    /// The indicator between the destination it left and the selected one.
    fn traveling_indicator(&self, rect: LayoutRect) -> Option<LayoutRect> {
        let all = self.geometry(rect);
        let from = all.get(self.travel.0)?.indicator;
        let to = all.get(self.core.selected)?.indicator;
        let t = self.travel.1.value();
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Some(LayoutRect::new(
            mix(from.x, to.x),
            mix(from.y, to.y),
            mix(from.width, to.width).max(0.0),
            mix(from.height, to.height).max(0.0),
        ))
    }

    /// Starts the way to a new selection and moves the lens along it.
    fn travel_tick(&mut self, dt: f32) -> bool {
        let selected = self.core.selected;
        match self.was_selected.replace(selected) {
            Some(before) if before != selected && self.lens.is_enabled() && !self.reduced => {
                self.travel.0 = before;
                self.travel.1.snap_to(0.0);
                self.travel.1.set_target(1.0);
            }
            _ => {}
        }
        self.travel.1.tick(dt);
        let on_its_way = (1.0 - self.travel.1.value()).abs() > 0.04;
        self.lens.tick(dt, on_its_way) || self.travel.1.is_active()
    }
}

impl Widget for Md3NavigationBar {
    fn requires_ordered_paint(&self) -> bool {
        self.glass || self.lens.is_up()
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
        if self.glass && !overlay {
            iron_controls::widget_kit::glass_chrome::paint_glass_chrome(
                &[0],
                clip,
                theme,
                primitives,
                text,
                out,
            );
        } else {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
        if !overlay && self.core.has_badge() {
            // In place, so that the lens shows them too.
            let (geos, inner) = (self.geometry(rect), clip.intersect(rect));
            let (mut pills, mut labels) = (Vec::new(), Vec::new());
            self.core
                .paint_badges(&geos, inner, theme, self.metrics, &mut pills);
            self.core
                .paint_badge_text(&geos, inner, theme, self.metrics, &mut labels);
            iron_engine_core::scene::paint::append_paint(out, &pills, &labels);
        }
        if !overlay && self.lens.is_up() {
            let lens = self
                .traveling_indicator(rect)
                .and_then(|r| self.lens.lens(r, 0, clip, theme));
            out.extend(lens);
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_leaf!(retained);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.lens
            .sync(ctx.ui_metrics.anatomy().held_handle, &ctx.motion);
        self.travel.1.set_motion(&ctx.motion);
        self.core.strings = ctx.strings();
        if self.core.sync_style(ctx) {
            self.retained.mark(Dirty::PAINT);
        }
        let rtl = ctx.is_rtl();
        if rtl != self.rtl {
            self.rtl = rtl;
            self.retained.mark(Dirty::ALL);
        }
        if ctx.is_glass(md3_design::StyleSlot::NavigationBar) != self.glass {
            self.glass = ctx.is_glass(md3_design::StyleSlot::NavigationBar);
            self.retained.mark(Dirty::ALL);
        }
        if let Some(reduced) = engine.reduced_motion {
            if self.reduced_seen != Some(reduced) {
                self.reduced_seen = Some(reduced);
                self.set_reduced_motion(reduced);
            }
        }
        if let Some(minimize) = &mut self.minimize {
            minimize.set_motion(&ctx.motion);
        }
        let height = self.bar_height();
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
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
        out.push(shape(
            rect,
            clip,
            [0.0; 4],
            theme
                .slot(md3_design::StyleSlot::NavigationBar, rect.height)
                .fill,
            md3_design::color::Argb::TRANSPARENT,
            0.0,
        ));
        self.core
            .paint(&self.geometry(rect), clip.intersect(rect), theme, out);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.core.paint_text(
            &self.geometry(rect),
            clip.intersect(rect),
            theme,
            theme.scheme().secondary,
            self.sizes().icon_size,
            self.label_style(),
            out,
        );
    }

    // With glass or the lens the ordered paint already placed the badges.
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.requires_ordered_paint() {
            let (geos, inner) = (self.geometry(rect), clip.intersect(rect));
            self.core
                .paint_badges(&geos, inner, theme, self.metrics, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.requires_ordered_paint() {
            let (geos, inner) = (self.geometry(rect), clip.intersect(rect));
            self.core
                .paint_badge_text(&geos, inner, theme, self.metrics, out);
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let rects = self.item_rects(rect);
        let response = self
            .core
            .handle_mirrored(event, &rects, KEY_LEFT, KEY_RIGHT, self.rtl)
            .unwrap_or(EventResponse::Ignored);
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::ALL);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        self.core.is_focusable()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        match self.core.focus_indicator(&self.geometry(rect)) {
            Some((shape, radii)) => {
                iron_engine_core::core::widget::FocusRing::Shape { rect: shape, radii }
            }
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.core.set_reduced_motion(reduced);
        self.reduced = reduced;
        if let Some(minimize) = &mut self.minimize {
            minimize.set_reduced_motion(reduced);
        }
        self.retained.mark(Dirty::ALL);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.core.tick(dt);
        if self.travel_tick(dt) {
            active = true;
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(minimize) = &mut self.minimize {
            if minimize.tick(dt) {
                active = true;
                if self.style == NavigationBarStyle::IconTop {
                    // The labels are gone half way, before the icons get there.
                    self.core.label_opacity = (1.0 - 2.0 * minimize.value()).max(0.0);
                }
                self.retained.mark(Dirty::ALL);
            }
        }
        if self.core.fading {
            self.retained.mark(Dirty::PAINT);
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(self.core.node(self.id, rect))
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        self.core
            .virtual_nodes_in(&self.geometry(rect), rect, self.core.strings)
    }
}
