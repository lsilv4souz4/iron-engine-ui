//! # Status bar
//!
//! `Md3StatusBar` is the thin bar at the bottom of a desktop window (for
//! example editors) that shows position, save state and background work. It
//! has three regions: leading, center and trailing. Each region takes any
//! number of [`StatusItem`]s: text, an icon with optional text, a compact text
//! button, a small linear progress bar, or any widget.
//!
//! Size: 24 dp high by default ([`Md3StatusBar::with_height`] allows up to
//! 28 dp), `surface_container` background and a 1 dp `outline_variant` line on
//! top. Optional thin separators go between the items of a region.
//!
//! Text items take a [`Prop`]: bind them to a signal and only that text node is
//! marked when the value changes; the bar is never rebuilt.
//!
//! RTL: under `ctx.is_rtl()` the leading region sits on the right and every
//! region lays its items from right to left.
//!
//! Accessibility: a `Status` node named by `UiStrings::status_bar_label` and
//! marked as a polite live region, so a change in its texts is announced
//! without interrupting the screen reader. Buttons are `Button` nodes in the
//! tab order; progress items are `ProgressBar` nodes.
//!
//! [`Md3StatusBar::with_hide_when_compact`] hides the bar in the Compact window
//! size class. Inside `Md3AdaptiveScaffold::with_status_bar` the bar is docked
//! at the very bottom, below the content and the bottom navigation.
//!
//! Structure: the regions and their items are mounted once, in the first
//! layout pass; configure the bar through the builders before mounting.

use crate::widget_kit::expressive_support::{activation_key, baseline_offset, is_activation_key};
use std::rc::Rc;

use iron_engine_core::layout::{AlignItems, JustifyContent, NodeId};

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleLive, AccessibleNode, AccessibleRange,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained, RetainedContainer};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, FocusRing, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::{FlexDivStyle, LayoutPosition};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::css::WindowSizeClass;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{layout_key, LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::TextLayout;

use super::extras::Md3LinearProgress;
use super::text::{Md3Text, TextOverflow};
use crate::widget_kit::primitives::Md3Icon;
use md3_design::StatusBarMetrics;

const MUTED: md3_design::ColorRole = md3_design::ColorRole::OnSurfaceVariant;

fn rect_instance(
    rect: LayoutRect,
    clip: LayoutRect,
    radius: f32,
    color: md3_design::color::Argb,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: rect.to_array(),
        clip_bounds: clip.intersect(rect).to_array(),
        corner_radii: [radius; 4],
        bg_color: color.to_linear_f32_rgba(),
        ..Default::default()
    }
}

/// One entry of a status bar region.
pub enum StatusItem {
    /// Text in `BodySmall`, `on_surface_variant` (fixed text or a signal).
    Text(Prop<String>),
    /// A 16 dp Material Symbols icon, with an optional text after it.
    Icon {
        /// Material Symbols icon name, such as `cloud_done`.
        icon: &'static str,
        /// Text after the icon, if any.
        text: Option<Prop<String>>,
    },
    /// A compact text button (20 dp high), focusable and in the tab order.
    Button {
        /// Button text (fixed text or a signal).
        label: Prop<String>,
        /// Called on click, Enter or Space.
        on_click: Rc<dyn Fn()>,
    },
    /// A small linear progress bar, 80 dp wide: `Some(0..=1)` is determinate,
    /// `None` indeterminate.
    Progress(Prop<Option<f32>>),
    /// Any widget, laid out as is.
    Widget(Box<dyn Widget>),
}

impl std::fmt::Debug for StatusItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.debug_tuple("Text").field(text).finish(),
            Self::Icon { icon, text } => f
                .debug_struct("Icon")
                .field("icon", icon)
                .field("text", text)
                .finish(),
            Self::Button { label, .. } => f
                .debug_struct("Button")
                .field("label", label)
                .finish_non_exhaustive(),
            Self::Progress(progress) => f.debug_tuple("Progress").field(progress).finish(),
            Self::Widget(widget) => f.debug_tuple("Widget").field(widget).finish(),
        }
    }
}

impl StatusItem {
    /// Text item (fixed text or a signal).
    pub fn text(text: impl Into<Prop<String>>) -> Self {
        Self::Text(text.into())
    }

    /// Icon without text.
    pub fn icon(icon: &'static str) -> Self {
        Self::Icon { icon, text: None }
    }

    /// Icon followed by a text (fixed text or a signal).
    pub fn icon_with_text(icon: &'static str, text: impl Into<Prop<String>>) -> Self {
        Self::Icon {
            icon,
            text: Some(text.into()),
        }
    }

    /// Compact text button.
    pub fn button(label: impl Into<Prop<String>>, on_click: impl Fn() + 'static) -> Self {
        Self::Button {
            label: label.into(),
            on_click: Rc::new(on_click),
        }
    }

    /// Determinate progress from 0 to 1 (fixed value or a signal).
    pub fn progress(value: impl Into<Prop<f32>>) -> Self {
        Self::Progress(value.into().some())
    }

    /// Indeterminate progress.
    pub fn indeterminate() -> Self {
        Self::Progress(Prop::from(None))
    }

    /// Any widget.
    pub fn widget(widget: impl Widget + 'static) -> Self {
        Self::Widget(Box::new(widget))
    }

    /// Builds the widget of this item.
    fn into_widget(self) -> Box<dyn Widget> {
        match self {
            Self::Text(text) => Box::new(status_text(text)),
            Self::Icon { icon, text } => {
                let symbol = match md3_icons::find_symbol(icon) {
                    Some(symbol) => Md3Icon::from_symbol(symbol),
                    None => Md3Icon::from_path(""),
                };
                let icon = Box::new(StatusIcon {
                    icon: symbol.with_color_role(MUTED),
                });
                match text {
                    Some(text) => {
                        Box::new(StatusRegion::group(vec![icon, Box::new(status_text(text))]))
                    }
                    None => icon,
                }
            }
            Self::Button { label, on_click } => Box::new(StatusButton::new(label, on_click)),
            Self::Progress(progress) => Box::new(StatusProgress::new(progress)),
            Self::Widget(widget) => widget,
        }
    }
}

#[cfg_attr(feature = "inspector", track_caller)]
fn status_text(text: Prop<String>) -> Md3Text {
    Md3Text::new(text)
        .with_role(TypeRole::BodySmall)
        .with_color_role(MUTED)
        .with_overflow(TextOverflow::Ellipsis)
}

/// Bar at the bottom of a window, with leading, center and trailing regions.
///
/// ```ignore
/// let line = Signal::new("Ln 1, Col 1".to_string());
/// let bar = Md3StatusBar::new()
///     .with_leading(StatusItem::icon_with_text("cloud_done", "Saved"))
///     .with_center(StatusItem::progress(0.4))
///     .with_trailing(StatusItem::text(&line))
///     .with_trailing(StatusItem::button("UTF-8", || println!("encoding")))
///     .with_separators(true);
/// ```
pub struct Md3StatusBar {
    id: WidgetId,
    /// Height asked with `with_height`; `None` follows the theme.
    height: Option<f32>,
    metrics: UiMetrics,
    separators: bool,
    hide_when_compact: bool,
    hidden: bool,
    docked: bool,
    strings: &'static UiStrings,
    leading: Vec<StatusItem>,
    center: Vec<StatusItem>,
    trailing: Vec<StatusItem>,
    assembled: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    /// Explicit changes over the theme's `StatusBarStrip` slot.
    style: crate::widget_kit::style::StyleOverride,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3StatusBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3StatusBar")
            .field("id", &self.id)
            .field("height", &self.height())
            .field("separators", &self.separators)
            .field("hide_when_compact", &self.hide_when_compact)
            .field("hidden", &self.hidden)
            .finish_non_exhaustive()
    }
}

impl Default for Md3StatusBar {
    fn default() -> Self {
        Self::new()
    }
}

impl Md3StatusBar {
    /// Creates an empty 24 dp status bar.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new() -> Self {
        Self {
            id: WidgetId::next(),
            height: None,
            metrics: UiMetrics::default(),
            separators: false,
            hide_when_compact: false,
            hidden: false,
            docked: false,
            strings: UiStrings::of(Locale::default()),
            leading: Vec::new(),
            center: Vec::new(),
            trailing: Vec::new(),
            assembled: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            style: crate::widget_kit::style::StyleOverride::NONE,
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    crate::style_override_builders!();

    /// Height in dp, from 24 (default) to 28.
    pub fn with_height(mut self, height: f32) -> Self {
        if height.is_finite() {
            self.height = Some(height);
        }
        self
    }

    /// Adds an item to the leading region (left in LTR, right in RTL).
    pub fn with_leading(mut self, item: StatusItem) -> Self {
        self.leading.push(item);
        self
    }

    /// Adds an item to the center region.
    pub fn with_center(mut self, item: StatusItem) -> Self {
        self.center.push(item);
        self
    }

    /// Adds an item to the trailing region (right in LTR, left in RTL).
    pub fn with_trailing(mut self, item: StatusItem) -> Self {
        self.trailing.push(item);
        self
    }

    /// Thin vertical separators between the items of each region (default off).
    pub fn with_separators(mut self, separators: bool) -> Self {
        self.separators = separators;
        self
    }

    /// Hides the bar in the Compact window size class (default off).
    pub fn with_hide_when_compact(mut self, hide: bool) -> Self {
        self.hide_when_compact = hide;
        self
    }

    /// Height of the bar in dp.
    pub fn height(&self) -> f32 {
        Self::height_for(self.height, &self.metrics)
    }

    /// Height asked for, clamped between the theme's height and its tallest bar.
    fn height_for(asked: Option<f32>, metrics: &UiMetrics) -> f32 {
        let bar = metrics.components().status_bar;
        asked.map_or(bar.height, |h| h.clamp(bar.height, bar.max_height))
    }

    /// `true` when the last layout hid the bar (Compact class with
    /// [`with_hide_when_compact`](Self::with_hide_when_compact)).
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Height the bar takes in a layout with `ctx`: 0 when it hides there.
    pub fn height_in(&self, ctx: &CssContext) -> f32 {
        if self.hides_in(ctx) {
            0.0
        } else {
            Self::height_for(self.height, &ctx.ui_metrics)
        }
    }

    fn hides_in(&self, ctx: &CssContext) -> bool {
        self.hide_when_compact && ctx.size_class() == WindowSizeClass::Compact
    }

    /// Docks the bar at the bottom edge of its parent (absolute position),
    /// for `Md3AdaptiveScaffold::with_status_bar`.
    pub fn set_docked(&mut self, docked: bool) {
        if self.docked != docked {
            self.docked = docked;
            self.retained.mark(Dirty::LAYOUT);
        }
    }

    /// Mounts the three regions and their items once, in the first layout pass.
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let separators = self.separators;
        let regions = [
            (
                std::mem::take(&mut self.leading),
                JustifyContent::FlexStart,
                true,
            ),
            (
                std::mem::take(&mut self.center),
                JustifyContent::Center,
                false,
            ),
            (
                std::mem::take(&mut self.trailing),
                JustifyContent::FlexEnd,
                true,
            ),
        ];
        self.children = regions
            .into_iter()
            .map(|(items, justify, grow)| {
                let mut children: Vec<Box<dyn Widget>> = Vec::new();
                for item in items {
                    if separators && !children.is_empty() {
                        children.push(Box::new(Separator::new()));
                    }
                    children.push(item.into_widget());
                }
                let gap = if separators {
                    RegionGap::Separated
                } else {
                    RegionGap::Items
                };
                Box::new(StatusRegion::new(children, justify, grow, gap)) as Box<dyn Widget>
            })
            .collect();
    }

    fn flex_style(&self) -> FlexDivStyle {
        let bar = self.metrics.components().status_bar;
        let height = if self.hidden { 0.0 } else { self.height() };
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height))
            .with_gap(bar.region_gap)
            .with_align_items(AlignItems::Center);
        if !self.hidden {
            // No top padding for the 1 dp border: a button's box is as high as
            // the bar, and what it paints is centered clear of the border.
            style = style.with_padding(0.0, bar.padding, 0.0, bar.padding);
        }
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        if self.docked {
            style = style.with_position(LayoutPosition::Absolute).with_inset(
                CssValue::Auto,
                CssValue::Dp(0.0),
                CssValue::Dp(0.0),
                CssValue::Dp(0.0),
            );
        }
        style
    }

    fn visible_children(&self) -> &[Box<dyn Widget>] {
        if self.hidden {
            &[]
        } else {
            &self.children
        }
    }
}

impl Widget for Md3StatusBar {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.assemble();
        self.strings = ctx.strings();
        let hidden = self.hides_in(ctx);
        if hidden != self.hidden {
            self.hidden = hidden;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let style = self.flex_style();
        let key = RetainedContainer::children_key(self.visible_children());
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        if !self.hidden {
            for child in &mut self.children {
                let child_node = child.laid_out(engine, ctx);
                self.child_node_ids.push(child_node);
            }
        }
        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.hidden {
            return;
        }
        let mut strip = crate::widget_kit::style::resolve(
            theme,
            md3_design::StyleSlot::StatusBarStrip,
            &self.style,
            rect.height,
        );
        // The border is the strip's top edge (a line), not an outline.
        let edge = strip.border.take();
        out.push(crate::widget_kit::style::paint_surface(
            theme, &strip, rect, clip, 1.0,
        ));
        if let Some((color, width)) = edge {
            let border = LayoutRect::new(rect.x, rect.y, rect.width, width);
            out.push(rect_instance(border, clip, 0.0, color));
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.visible_children()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        if self.hidden {
            &mut []
        } else {
            &mut self.children
        }
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        // Hidden items still follow their signals, so wire every child.
        self.assemble();
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if self.hidden {
            return None;
        }
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Status, rect)
                .with_label(self.strings.status_bar_label)
                .with_live(AccessibleLive::Polite),
        )
    }
}

/// A row of items that mirrors under RTL: the regions of the bar and the
/// icon + text group.
#[derive(Debug)]
struct StatusRegion {
    id: WidgetId,
    justify: JustifyContent,
    grow: bool,
    gap: RegionGap,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

/// What the space between the children of a region stands for; the theme
/// gives the number at every layout.
#[derive(Debug, Clone, Copy)]
enum RegionGap {
    /// Between items.
    Items,
    /// Between an item and a separator.
    Separated,
    /// Between an icon and its text.
    Icon,
}

/// Icon of an item: its size follows the theme at every layout.
#[derive(Debug)]
struct StatusIcon {
    icon: Md3Icon,
}

impl Widget for StatusIcon {
    iron_engine_core::delegate_widget! {
        icon;
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            let size = ctx.ui_metrics.components().status_bar.icon;
            if size.is_finite() {
                // The icon notices the new field in its own layout.
                self.icon.size = size.clamp(8.0, 256.0);
            }
            self.icon.laid_out(engine, ctx)
        }
        // Writing `layout` stops the forwarding of these two, and without
        // them the bar would never be clean and would lay out every frame.
        // The icon keeps its own retained layout: the size is in its style.
        fn retained_layout(&self) -> bool {
            self.icon.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.icon.layout_clean()
        }
    }
}

impl StatusRegion {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(
        children: Vec<Box<dyn Widget>>,
        justify: JustifyContent,
        grow: bool,
        gap: RegionGap,
    ) -> Self {
        Self {
            id: WidgetId::next(),
            justify,
            grow,
            gap,
            children,
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    /// Icon and text side by side.
    #[cfg_attr(feature = "inspector", track_caller)]
    fn group(children: Vec<Box<dyn Widget>>) -> Self {
        Self::new(children, JustifyContent::FlexStart, false, RegionGap::Icon)
    }

    fn flex_style(&self, bar: &StatusBarMetrics) -> FlexDivStyle {
        let gap = match self.gap {
            RegionGap::Items => bar.item_gap,
            RegionGap::Separated => bar.separated_gap,
            RegionGap::Icon => bar.icon_gap,
        };
        let mut style = FlexDivStyle::row()
            .with_gap(gap)
            .with_align_items(AlignItems::Center)
            .with_justify_content(self.justify);
        if self.grow {
            // Leading and trailing share the free space equally, so the center
            // region stays centered.
            style = style.with_width(CssValue::Dp(0.0)).with_flex_grow(1.0);
        } else {
            style.flex_shrink = 0.0;
        }
        style
    }
}

impl Widget for StatusRegion {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let style = self.flex_style(&ctx.ui_metrics.components().status_bar);
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_node_ids);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
}

/// Thin vertical line between two items.
#[derive(Debug)]
struct Separator {
    id: WidgetId,
    retained: Retained,
}

impl Separator {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new() -> Self {
        Self {
            id: WidgetId::next(),
            retained: Retained::new(),
        }
    }
}

impl Widget for Separator {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(1.0))
            .with_height(CssValue::Dp(
                ctx.ui_metrics.components().status_bar.separator_height,
            ));
        style.flex_shrink = 0.0;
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
        out.push(rect_instance(
            rect,
            clip,
            0.0,
            crate::widget_kit::style::resolve(
                theme,
                md3_design::StyleSlot::StatusBarStrip,
                &crate::widget_kit::style::StyleOverride::NONE,
                rect.height,
            )
            .border
            .map_or(md3_design::color::Argb::TRANSPARENT, |(color, _)| color),
        ));
    }
}

/// Compact text button: `LabelMedium` in `primary`, with a state layer for
/// hover, press and focus. It paints 20 dp and takes presses over the whole
/// height of the bar.
struct StatusButton {
    id: WidgetId,
    label: String,
    label_bind: Option<Bind<String>>,
    on_click: Rc<dyn Fn()>,
    metrics: UiMetrics,
    hovered: bool,
    pressed: bool,
    focused: bool,
    /// Animated change between the styles of two interaction states
    /// (`StatusBar` slot).
    fade: crate::widget_kit::state_fade::StateFade,
    retained: Retained,
}

impl std::fmt::Debug for StatusButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatusButton")
            .field("id", &self.id)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

impl StatusButton {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(label: Prop<String>, on_click: Rc<dyn Fn()>) -> Self {
        let retained = Retained::new();
        let (label, label_bind) = label.into_parts();
        let label_bind = label_bind.map(|b| {
            b.marking(
                retained.handle(),
                Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT,
            )
        });
        Self {
            id: WidgetId::next(),
            label,
            label_bind,
            on_click,
            metrics: UiMetrics::default(),
            hovered: false,
            pressed: false,
            focused: false,
            fade: Default::default(),
            retained,
        }
    }

    fn type_style(&self) -> iron_engine_core::core::metrics::TypeStyle {
        self.metrics.type_style(TypeRole::LabelMedium)
    }

    /// The painted part of the box: `button_height`, centered.
    fn drawn(&self, rect: LayoutRect) -> LayoutRect {
        let bar = self.metrics.components().status_bar;
        let height = bar.button_height.min(rect.height);
        LayoutRect::new(
            rect.x,
            rect.y + (rect.height - height) * 0.5,
            rect.width,
            height,
        )
    }

    /// The interaction state for the style by state: hovered, pressed, and
    /// focused while the focus shows.
    fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        md3_design::app_style::InteractionState::REST
            .hovered(self.hovered)
            .pressed(self.pressed)
            .focused(self.focused && iron_engine_core::core::interaction::focus_visible())
    }

    /// What the theme sets for the state the button is in.
    fn state_mix(
        &self,
        theme: &ThemeManager,
        height: f32,
    ) -> crate::widget_kit::state_fade::StateMix {
        self.fade.mix(
            theme,
            md3_design::app_style::StyleSlot::StatusBar,
            &crate::widget_kit::style::StyleOverride::NONE,
            height,
            || self.interaction_state(),
        )
    }

    /// The theme's state-layer opacity for the state the button is in:
    /// press over focus over hover.
    fn state_opacity(&self, levels: &md3_design::tokens::StateLayerOpacity) -> f32 {
        if self.pressed {
            levels.press
        } else if self.focused {
            levels.focus
        } else if self.hovered {
            levels.hover
        } else {
            0.0
        }
    }

    /// Updates a visual state flag and marks paint when it changed.
    fn set_state(flag: &mut bool, value: bool, flags: &DirtyFlags) -> bool {
        let changed = *flag != value;
        if changed {
            *flag = value;
            flags.mark(Dirty::PAINT);
        }
        changed
    }

    fn activate(&self) {
        (self.on_click)();
    }
}

impl Widget for StatusButton {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
    }

    fn tick(&mut self, dt: f32) -> bool {
        if Bind::sync(self.label_bind.as_ref(), &mut self.label) {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        fading
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.fade.set_reduced_motion(reduced);
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        Bind::sync(self.label_bind.as_ref(), &mut self.label);
        self.metrics = ctx.ui_metrics;
        if let Some(reduced) = engine.reduced_motion {
            self.fade.set_reduced_motion(reduced);
        }
        let state = self.interaction_state();
        if self.fade.sync(
            md3_design::app_style::StyleSlot::StatusBar,
            &crate::widget_kit::style::StyleOverride::NONE,
            ctx,
            || state,
        ) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let text_width = TextLayout::shape_styled(&self.label, &self.type_style())
            .width
            .ceil();
        let bar = self.metrics.components().status_bar;
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(text_width + 2.0 * bar.button_padding))
            .with_height(CssValue::Dp(bar.height.max(bar.button_height)));
        style.flex_shrink = 0.0;
        let key = layout_key(&self.label.as_str());
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> FocusRing {
        crate::widget_kit::style::focus_ring(
            theme,
            self.drawn(rect),
            md3_design::app_style::StyleSlot::StatusBar,
            &crate::widget_kit::style::StyleOverride::NONE,
        )
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let rect = self.drawn(rect);
        let mix = self.state_mix(theme, rect.height);
        let opacity = mix.layer_opacity(self.state_opacity(&theme.state_layers()));
        if opacity <= 0.0 && mix.is_empty() {
            return;
        }
        let radius = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::StatusBar,
            &crate::widget_kit::style::StyleOverride::NONE,
            rect.height,
        )
        .radii
        .top_left;
        // The button paints no background of its own: the fill and the
        // border of the state go under the layer.
        out.extend(mix.part(rect, clip, [radius; 4], None, 1.0));
        if opacity > 0.0 {
            let alpha = (opacity * 255.0).round() as u8;
            let color = mix.layer_color(theme.scheme().on_surface).with_alpha(alpha);
            out.push(rect_instance(rect, clip, radius, color));
        }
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
        let rect = self.drawn(rect);
        let style = self.type_style();
        let width = TextLayout::shape_styled(&self.label, &style).width;
        let x = rect.x + ((rect.width - width) * 0.5).max(0.0);
        let baseline = rect.y + rect.height * 0.5 + baseline_offset(style.size);
        out.push(TextDrawCommand::styled(
            self.label.clone(),
            x,
            baseline,
            &style,
            self.state_mix(theme, rect.height)
                .content(theme.scheme().primary)
                .to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ));
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let inside = rect.contains_point(event.client_x, event.client_y);
        let flags = self.retained.handle();
        match event.kind {
            DomEventKind::Focus => {
                Self::set_state(&mut self.focused, true, &flags);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                Self::set_state(&mut self.focused, false, &flags);
                Self::set_state(&mut self.pressed, false, &flags);
                Self::set_state(&mut self.hovered, false, &flags);
                EventResponse::Handled
            }
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                if Self::set_state(&mut self.hovered, inside, &flags) {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if Self::set_state(&mut self.hovered, false, &flags) {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if inside => {
                Self::set_state(&mut self.pressed, true, &flags);
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } => {
                if Self::set_state(&mut self.pressed, false, &flags) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerCancel => {
                Self::set_state(&mut self.pressed, false, &flags);
                Self::set_state(&mut self.hovered, false, &flags);
                EventResponse::Handled
            }
            _ if activation_key(event).is_key() => {
                // A held Enter or Space activates once.
                if is_activation_key(event) {
                    self.activate();
                }
                EventResponse::Consumed
            }
            DomEventKind::Click if inside => {
                self.activate();
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Button, rect)
                .with_label(self.label.clone())
                .with_focusable(true)
                .with_focused(self.focused),
        )
    }
}

/// Small linear progress bar (80 × 4 dp) following a progress source.
#[derive(Debug)]
struct StatusProgress {
    bar: Md3LinearProgress,
    bind: Option<Bind<Option<f32>>>,
    reduced_motion: bool,
    strings: &'static UiStrings,
    retained: Retained,
}

impl StatusProgress {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(progress: Prop<Option<f32>>) -> Self {
        let retained = Retained::new();
        let (initial, bind) = progress.into_parts();
        let bind = bind.map(|b| b.marking(retained.handle(), Dirty::PAINT));
        let mut bar = Md3LinearProgress::indeterminate();
        bar.set_progress(Self::clean_value(initial));
        Self {
            bar,
            bind,
            reduced_motion: false,
            strings: UiStrings::of(Locale::default()),
            retained,
        }
    }

    fn clean_value(value: Option<f32>) -> Option<f32> {
        value.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0))
    }

    /// The indeterminate bar moves on every frame (unless motion is reduced).
    fn animating(&self) -> bool {
        self.bar.progress().is_none() && !self.reduced_motion
    }
}

impl Widget for StatusProgress {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && !self.animating()
    }

    fn id(&self) -> WidgetId {
        self.bar.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.bind.as_ref(), &wake);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.bar.set_reduced_motion(reduced);
            self.retained.mark(Dirty::PAINT);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(value) = self.bind.as_ref().and_then(Bind::take) {
            self.bar.set_progress(Self::clean_value(value));
            self.retained.mark(Dirty::PAINT);
        }
        if self.animating() {
            self.bar.tick(dt);
            self.retained.mark(Dirty::PAINT);
            return true;
        }
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        if let Some(value) = self.bind.as_ref().and_then(Bind::take) {
            self.bar.set_progress(Self::clean_value(value));
        }
        self.strings = ctx.strings();
        let bar = ctx.ui_metrics.components().status_bar;
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(bar.progress_width))
            .with_height(CssValue::Dp(bar.progress_height));
        style.flex_shrink = 0.0;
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
        self.bar.render(rect, clip, theme, out);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let node = AccessibleNode::new(self.bar.id, AccessibilityRole::ProgressBar, rect)
            .with_label(self.strings.progress_label);
        Some(match self.bar.progress() {
            Some(p) => node
                .with_value(format!("{:.0}%", p * 100.0))
                .with_range(AccessibleRange::new(f64::from(p) * 100.0, 0.0, 100.0)),
            None => node.with_value(self.strings.indeterminate),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::layout::engine::LayoutBoxes;

    /// The status button reads the theme's central opacities: a different
    /// hover opacity changes its layer, and the state layer turned off
    /// paints none.
    #[test]
    fn the_hover_layer_follows_the_central_opacity_and_the_switch() {
        let mut button = StatusButton::new(Prop::from("Ln 1".to_string()), Rc::new(|| {}));
        button.hovered = true;
        let rect = LayoutRect::new(0.0, 0.0, 80.0, 20.0);
        let alpha = |theme: &ThemeManager| {
            let mut out = Vec::new();
            button.render(rect, rect, theme, &mut out);
            out.first().map(|p| p.bg_color[3])
        };
        let default = alpha(&ThemeManager::default());
        let mut theme = ThemeManager::default();
        theme.set_state_layers(md3_design::tokens::StateLayerOpacity {
            hover: 0.30,
            ..md3_design::tokens::StateLayerOpacity::DEFAULT
        });
        let themed = f32::from((0.30_f32 * 255.0).round() as u8) / 255.0;
        assert!(alpha(&theme).is_some_and(|a| (a - themed).abs() < 1e-3));
        let expected = f32::from((0.08_f32 * 255.0).round() as u8) / 255.0;
        assert!(default.is_some_and(|a| (a - expected).abs() < 1e-3));
        theme.set_state_layer(false);
        assert_eq!(alpha(&theme), None);
    }
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::core::theme::TextDirection;
    use iron_engine_core::core::widget::{render_widget_tree, RenderOutput};
    use std::cell::Cell;

    /// Window without a host: the same layout engine between frames.
    struct Window {
        engine: LayoutEngine,
        theme: ThemeManager,
        boxes: LayoutBoxes,
    }

    impl Window {
        fn new() -> Self {
            Self {
                engine: LayoutEngine::new(),
                theme: ThemeManager::default(),
                boxes: LayoutBoxes::default(),
            }
        }

        fn frames(&mut self, root: &mut Box<dyn Widget>, ctx: CssContext) {
            let ctx = ctx.with_ui_metrics(self.theme.ui_metrics());
            for _ in 0..2 {
                render_widget_tree(
                    root,
                    &mut self.engine,
                    &ctx,
                    &self.theme,
                    ctx.viewport_width,
                    ctx.viewport_height,
                    &mut RenderOutput::new(
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut self.boxes,
                    ),
                );
            }
        }

        fn rect(&self, id: WidgetId) -> LayoutRect {
            self.boxes
                .get(&id)
                .copied()
                .unwrap_or(LayoutRect::new(-1.0, -1.0, 0.0, 0.0))
        }
    }

    fn bar(root: &dyn Widget) -> Option<&Md3StatusBar> {
        root.as_any().downcast_ref::<Md3StatusBar>()
    }

    /// Id of the first widget of each region.
    fn first_item_ids(root: &dyn Widget) -> Vec<WidgetId> {
        root.children()
            .iter()
            .filter_map(|region| region.children().first().map(|w| w.id()))
            .collect()
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn three_regions() -> Md3StatusBar {
        Md3StatusBar::new()
            .with_leading(StatusItem::text("Ln 1, Col 1"))
            .with_center(StatusItem::text("Ready"))
            .with_trailing(StatusItem::text("UTF-8"))
    }

    #[test]
    fn regions_go_left_center_right_in_ltr() {
        let mut root: Box<dyn Widget> = Box::new(three_regions());
        let mut window = Window::new();
        window.frames(&mut root, CssContext::new(900.0, 600.0));
        let ids = first_item_ids(root.as_ref());
        assert_eq!(ids.len(), 3);
        let [lead, center, trail] = [0, 1, 2].map(|i| window.rect(ids[i]));
        let bar_rect = window.rect(root.id());
        assert_eq!(bar_rect.height, StatusBarMetrics::MATERIAL3.height);
        assert!(
            lead.x < center.x && center.x < trail.x,
            "{lead:?} {center:?} {trail:?}"
        );
        assert!(
            lead.x <= bar_rect.x + StatusBarMetrics::MATERIAL3.padding + 0.5,
            "{lead:?}"
        );
        assert!(
            trail.x + trail.width
                >= bar_rect.x + bar_rect.width - StatusBarMetrics::MATERIAL3.padding - 0.5
        );
        // The center item is centered in the bar.
        let middle = center.x + center.width * 0.5;
        assert!((middle - bar_rect.width * 0.5).abs() < 1.0, "{center:?}");
    }

    #[test]
    fn regions_mirror_in_rtl() {
        let mut root: Box<dyn Widget> =
            Box::new(three_regions().with_leading(StatusItem::text("Second")));
        let mut window = Window::new();
        // The tree takes direction and locale from the theme.
        window.theme.set_text_direction(TextDirection::Rtl);
        window.frames(&mut root, CssContext::new(900.0, 600.0));
        let ids = first_item_ids(root.as_ref());
        let [lead, center, trail] = [0, 1, 2].map(|i| window.rect(ids[i]));
        assert!(
            trail.x < center.x && center.x < lead.x,
            "{lead:?} {center:?} {trail:?}"
        );
        // Inside the leading region the second item goes left of the first.
        let second = root.children()[0].children()[1].id();
        assert!(window.rect(second).x < lead.x);
    }

    #[test]
    fn status_role_named_by_locale() {
        for (locale, name) in [
            (Locale::EnUs, "Status bar"),
            (Locale::PtBr, "Barra de status"),
        ] {
            let mut root: Box<dyn Widget> = Box::new(three_regions());
            let mut window = Window::new();
            window.theme.set_locale_tag(locale.tag());
            window.frames(&mut root, CssContext::new(900.0, 600.0));
            let node = root.accessibility_node(LayoutRect::new(0.0, 0.0, 900.0, 24.0));
            assert_eq!(
                node.as_ref().map(|n| n.role),
                Some(AccessibilityRole::Status)
            );
            assert_eq!(
                node.as_ref().and_then(|n| n.live),
                Some(AccessibleLive::Polite)
            );
            assert_eq!(node.and_then(|n| n.label), Some(name.to_string()));
        }
    }

    #[test]
    fn text_item_follows_signal_without_remounting() {
        let position = Signal::new("Ln 1, Col 1".to_string());
        let mut root: Box<dyn Widget> =
            Box::new(Md3StatusBar::new().with_leading(StatusItem::text(position)));
        let mut window = Window::new();
        window.frames(&mut root, CssContext::new(900.0, 600.0));
        let before = first_item_ids(root.as_ref());
        position.set("Ln 42, Col 7".to_string());
        window.frames(&mut root, CssContext::new(900.0, 600.0));
        let after = first_item_ids(root.as_ref());
        assert_eq!(before, after, "the text widget was not remounted");
        let text = root.children()[0].children()[0]
            .as_any()
            .downcast_ref::<Md3Text>()
            .map(Md3Text::text);
        assert_eq!(text.as_deref(), Some("Ln 42, Col 7"));
    }

    #[test]
    fn button_click_runs_callback_and_is_focusable() {
        let clicks = Rc::new(Cell::new(0));
        let counter = clicks.clone();
        let mut root: Box<dyn Widget> = Box::new(Md3StatusBar::new().with_trailing(
            StatusItem::button("UTF-8", move || counter.set(counter.get() + 1)),
        ));
        let mut window = Window::new();
        window.frames(&mut root, CssContext::new(900.0, 600.0));
        let button = &mut root.children_mut()[2].children_mut()[0];
        assert!(button.is_focusable());
        let id = button.id();
        let rect = window.rect(id);
        // The press takes the whole bar, the layer keeps the drawn height.
        assert_eq!(rect.height, StatusBarMetrics::MATERIAL3.height);
        let (x, y) = (rect.x + 2.0, rect.y + 0.5);
        let _ = button.handle_event(&DomEvent::pointer_move(x, y), rect);
        let mut layer = Vec::new();
        button.render(rect, rect, &ThemeManager::default(), &mut layer);
        let drawn = StatusBarMetrics::MATERIAL3.button_height;
        assert_eq!(
            layer.first().map(|p| (p.bounds[1], p.bounds[3])),
            Some((rect.y + (rect.height - drawn) * 0.5, drawn))
        );
        let _ = button.handle_event(&DomEvent::click(x, y), rect);
        assert_eq!(clicks.get(), 1);
        // Enter activates it too.
        let enter = DomEvent::new(DomEventKind::KeyDown {
            key_code: 13,
            shift: false,
            ctrl: false,
            alt: false,
        });
        let _ = button.handle_event(&enter, rect);
        assert_eq!(clicks.get(), 2);
        let node = button.accessibility_node(rect);
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::Button)
        );
        assert_eq!(node.and_then(|n| n.label), Some("UTF-8".to_string()));
    }

    #[test]
    fn tick_is_false_at_rest() {
        let mut root: Box<dyn Widget> = Box::new(
            three_regions()
                .with_leading(StatusItem::icon_with_text("cloud_done", "Saved"))
                .with_trailing(StatusItem::button("UTF-8", || {}))
                .with_center(StatusItem::progress(0.5))
                .with_separators(true),
        );
        let mut window = Window::new();
        window.frames(&mut root, CssContext::new(900.0, 600.0));
        assert!(!root.tick(0.016));
        assert!(!root.tick(0.016));
    }

    #[test]
    fn indeterminate_progress_animates_and_determinate_follows_signal() {
        let value = Signal::new(0.25_f32);
        let mut indeterminate = StatusProgress::new(Prop::from(None));
        assert!(indeterminate.tick(0.016));
        let mut progress = StatusProgress::new(Prop::from(&value).some());
        assert!(!progress.tick(0.016));
        assert_eq!(progress.bar.progress(), Some(0.25));
        value.set(0.75);
        let _ = progress.tick(0.016);
        assert_eq!(progress.bar.progress(), Some(0.75));
    }

    #[test]
    fn separators_go_between_items() {
        let mut status = Md3StatusBar::new()
            .with_leading(StatusItem::text("A"))
            .with_leading(StatusItem::text("B"))
            .with_leading(StatusItem::text("C"))
            .with_separators(true);
        status.assemble();
        // A | B | C
        assert_eq!(status.children[0].children().len(), 5);
    }

    #[test]
    fn hides_in_compact_windows_when_asked() {
        let mut root: Box<dyn Widget> = Box::new(three_regions().with_hide_when_compact(true));
        let mut window = Window::new();
        window.frames(&mut root, CssContext::new(400.0, 600.0));
        assert!(bar(root.as_ref()).is_some_and(Md3StatusBar::is_hidden));
        assert!(root.children().is_empty());
        assert!(root
            .accessibility_node(LayoutRect::new(0.0, 0.0, 400.0, 0.0))
            .is_none());
        window.frames(&mut root, CssContext::new(900.0, 600.0));
        assert!(bar(root.as_ref()).is_some_and(|b| !b.is_hidden()));
        assert_eq!(root.children().len(), 3);
        assert_eq!(
            window.rect(root.id()).height,
            StatusBarMetrics::MATERIAL3.height
        );
    }

    #[test]
    fn height_is_clamped_to_24_28() {
        assert_eq!(Md3StatusBar::new().with_height(28.0).height(), 28.0);
        assert_eq!(Md3StatusBar::new().with_height(40.0).height(), 28.0);
        assert_eq!(Md3StatusBar::new().with_height(10.0).height(), 24.0);
    }
}
