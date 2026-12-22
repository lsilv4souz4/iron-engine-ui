//! # MD3 Navigation and Adaptive Layout
//!
//! Md3TopAppBar and Md3AdaptiveScaffold; the scaffold chooses bar, rail or drawer
//! depending on the width. Those modes are not separate public components.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::dirty::{Dirty, Retained, RetainedContainer};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::NodeId;
use md3_design::tokens::WindowSizeClass;
use std::cell::Cell;

use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::core::{metrics::UiMetrics, theme::ThemeManager};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::{wrap_lines_weighted, TextLayout};

use crate::navigation_family::navigation_support::{NavCore, NavDestination};
use iron_controls::status_bar::Md3StatusBar;
use iron_controls::widget_kit::expressive_support::{
    key_code, KEY_DOWN, KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT, KEY_UP,
};

/// Top bar (TopAppBar).
#[derive(Debug, Clone, PartialEq)]
pub struct Md3TopAppBar {
    metrics: UiMetrics,
    strings: &'static UiStrings,
    /// Widget identifier.
    pub id: WidgetId,
    // The title and the icon are private and changed through
    // setters that mark, so the bar's paint is retained.
    title: String,
    leading_icon: Option<&'static str>,
    /// Glass on the navigation layer, read from the layout context.
    glass: bool,
    /// Text direction of the last layout. In RTL the icon sits at the
    /// right edge and the title ends before it.
    rtl: bool,
    retained: Retained,
}

impl Md3TopAppBar {
    /// Creates a top bar with the given title.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            id: WidgetId::next(),
            title: title.into(),
            leading_icon: None,
            glass: false,
            rtl: false,
            retained: Retained::new(),
        }
    }

    /// Sets the icon shown before the title (builder).
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.set_leading_icon(Some(icon));
        self
    }

    /// Title of the bar.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// A new title (lays the bar out again: it may wrap).
    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if self.title != title {
            self.title = title;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Icon shown before the title, if any.
    pub fn leading_icon(&self) -> Option<&'static str> {
        self.leading_icon
    }

    /// A new icon before the title, or none (lays the bar out again).
    pub fn set_leading_icon(&mut self, icon: Option<&'static str>) {
        if self.leading_icon != icon {
            self.leading_icon = icon;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Room the leading icon takes before the title.
    fn title_offset(&self) -> f32 {
        if self.leading_icon.is_some() {
            36.0
        } else {
            0.0
        }
    }

    /// Everything the height measure reads besides the style.
    fn layout_key(&self) -> u64 {
        let icon_space: f32 = if self.leading_icon.is_some() {
            36.0
        } else {
            0.0
        };
        iron_engine_core::layout::layout_key(&(&self.title, icon_space.to_bits()))
    }

    /// Layout style of the bar.
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::space_between()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(
                self.metrics.components().control.app_bar_height,
            ))
            .with_padding(0.0, 24.0, 0.0, 24.0)
    }
}

impl Widget for Md3TopAppBar {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn requires_ordered_paint(&self) -> bool {
        self.glass
    }

    /// The bar is a toolbar container (it had no node); its title is
    /// a heading inside it (`virtual_accessibility_nodes`).
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        Some(
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::Toolbar,
                rect,
            )
            .with_label(self.title.clone()),
        )
    }

    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        if self.title.is_empty() {
            return Vec::new();
        }
        let start = 24.0 + self.title_offset();
        // The title area runs from the start edge (the right in RTL).
        let x = if self.rtl {
            rect.x + 24.0
        } else {
            rect.x + start
        };
        let bounds = LayoutRect::new(x, rect.y, (rect.width - start - 24.0).max(0.0), rect.height);
        let mut heading = iron_engine_core::core::accessibility::AccessibleNode::new(
            WidgetId::from_key((self.id.0, "top-app-bar-title")),
            iron_engine_core::core::accessibility::AccessibilityRole::Heading,
            bounds,
        )
        .with_label(self.title.clone());
        heading.level = Some(1);
        vec![heading]
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
    }

    fn ordered_paint(
        &self,
        _rect: LayoutRect,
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
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.glass = ctx.is_glass(md3_design::StyleSlot::AppBar);
        self.strings = ctx.strings();
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // M3 small top app bar: title-large.
        let title_style = self.metrics.type_style(TypeRole::TitleLarge);
        let mut style = self.flex_style();
        style.height = CssValue::Auto;
        style.min_height = CssValue::Dp(self.metrics.row_height(
            self.metrics.components().control.app_bar_height,
            title_style.line_height,
            14.0,
        ));
        let m = self.metrics;
        let icon_space: f32 = if self.leading_icon.is_some() {
            36.0
        } else {
            0.0
        };
        // Key = everything the closure captures (metrics stay with the engine).
        let key = self.layout_key();
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let title_ref = &self.title;
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                let title = title_ref.clone();
                move |width| {
                    (wrap_lines_weighted(
                        &title,
                        title_style.size,
                        title_style.weight,
                        (width - icon_space).max(1.0),
                    )
                    .len() as f32
                        * title_style.line_height
                        + 2.0 * m.padding(14.0))
                    .max(m.row_height(
                        m.components().control.app_bar_height,
                        title_style.line_height,
                        14.0,
                    ))
                }
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let bar = theme.slot(md3_design::StyleSlot::AppBar, rect.height);
        instances.push(iron_controls::widget_kit::style::paint_surface(
            theme, &bar, rect, clip, 1.0,
        ));
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let fg = theme.scheme().on_surface.to_linear_f32_rgba();
        let icon_space: f32 = if self.leading_icon.is_some() {
            36.0
        } else {
            0.0
        };
        // In RTL the icon sits 24 dp from the right edge and each title
        // line ends where the icon's room begins.
        let icon_x = if self.rtl {
            rect.x + rect.width - 48.0
        } else {
            rect.x + 24.0
        };
        let title_end = rect.x + rect.width - 24.0 - icon_space;
        if let Some(icon) = self.leading_icon {
            text_commands.push(iron_engine_core::core::widget::TextDrawCommand::icon(
                icon,
                icon_x,
                rect.y + (rect.height - 24.0) * 0.5,
                24,
                fg,
                clip.intersect(rect).to_array(),
            ));
        }
        let title_style = self.metrics.type_style(TypeRole::TitleLarge);
        let lines = wrap_lines_weighted(
            &self.title,
            title_style.size,
            title_style.weight,
            (rect.width - 48.0 - icon_space).max(1.0),
        );
        let h = title_style.line_height;
        let top = rect.y + (rect.height - lines.len() as f32 * h) * 0.5;
        for (i, line) in lines.iter().enumerate() {
            let x = if self.rtl {
                title_end
                    - iron_controls::widget_kit::expressive_support::styled_text_width(
                        line,
                        &title_style,
                    )
            } else {
                rect.x + 24.0 + icon_space
            };
            text_commands.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                line,
                x,
                top + (i as f32 + 0.5) * h + baseline_offset(title_style.size),
                &title_style,
                fg,
                clip.intersect(rect).to_array(),
            ));
        }
    }
}

/// Individual navigation item with an icon and a label.
#[derive(Debug, Clone, PartialEq)]
pub struct NavigationItem {
    /// Label of the item.
    pub label: String,
    /// SVG path of the icon.
    pub icon_path: &'static str,
    /// Whether the item is selected.
    pub is_selected: bool,
}

impl NavigationItem {
    /// Creates a navigation item with a label, icon and state.
    pub fn new(label: impl Into<String>, icon_path: &'static str, selected: bool) -> Self {
        Self {
            label: label.into(),
            icon_path,
            is_selected: selected,
        }
    }
}

/// Shape of the scaffold navigation. The limits come from
/// `WindowSizeClass`: Compact → bottom bar, Medium → rail, larger → drawer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavigationMode {
    /// Bottom bar (compact screens).
    BottomBar,
    /// Side rail (medium screens).
    Rail,
    /// Side drawer (large screens).
    Drawer,
}

impl NavigationMode {
    /// Chooses the navigation shape from the available width.
    pub fn from_width(width: f32) -> Self {
        WindowSizeClass::from_width(width).into()
    }
    /// Legacy name ("bottom_bar", "rail", "drawer").
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BottomBar => "bottom_bar",
            Self::Rail => "rail",
            Self::Drawer => "drawer",
        }
    }
}

/// Compact → bar, Medium → rail, Expanded or larger → drawer. This is the same
/// rule the width-based layout has always used (600/840 dp).
impl From<WindowSizeClass> for NavigationMode {
    fn from(size_class: WindowSizeClass) -> Self {
        match size_class {
            WindowSizeClass::Compact => Self::BottomBar,
            WindowSizeClass::Medium => Self::Rail,
            _ => Self::Drawer,
        }
    }
}

/// Master Adaptive Scaffold that reacts to the window size class.
///
/// Selection, arrows, Home/End and activation by the screen reader
/// go through the same `NavCore` as the bar, the rail and the drawer; selection
/// follows focus (arrows select). `with_on_select` reports each
/// change made by the user.
pub struct Md3AdaptiveScaffold {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    indicator_motion: iron_engine_core::core::animation::SpringTrack,
    reduced_motion: bool,
    animated_navigation: bool,
    /// Widget identifier.
    pub id: WidgetId,
    // `style`, `items` and `selected_index` are private and change
    // through setters that mark, so `layout_clean`/`tick_idle` do not hash
    // every label to notice a direct write.
    style: FlexDivStyle,
    allocated_width: Option<f32>,
    layout_dirty: bool,
    focused: bool,
    items: Vec<NavigationItem>,
    selected_index: usize,
    /// Content shown next to the navigation, if any. With
    /// [`with_status_bar`](Self::with_status_bar) this holds an internal frame
    /// that wraps the content and the bar; use
    /// [`with_content`](Self::with_content) or [`set_content`](Self::set_content)
    /// to replace the content and keep the bar.
    pub content: Option<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    /// Height of the docked status bar in the last layout (0 without one).
    status_height: f32,
    /// Selection, focus and stable destination IDs in the shared
    /// navigation core. `items`/`selected_index` remain the
    /// public source; the core is synchronized with them on every event.
    nav: NavCore,
    /// Text direction of the last layout; in RTL, Left advances and
    /// Right goes back.
    rtl: bool,
    retained: RetainedContainer,
    /// Item height for a width (`(width bits, height)`): every label
    /// wrapped once per width, not once per item query. Dropped when the
    /// items or the metrics change.
    item_height_memo: Cell<Option<(u32, f32)>>,
}

impl std::fmt::Debug for Md3AdaptiveScaffold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3AdaptiveScaffold")
            .field("id", &self.id)
            .field("items", &self.items)
            .field("selected_index", &self.selected_index)
            .field("has_on_select", &self.nav.on_selected.is_some())
            .finish_non_exhaustive()
    }
}

fn nav_core(items: &[NavigationItem], selected: usize, strings: &'static UiStrings) -> NavCore {
    let mut core = NavCore::new(
        strings.navigation,
        items
            .iter()
            .map(|item| NavDestination::new(item.label.clone(), item.icon_path))
            .collect(),
    );
    core.set_selected(selected);
    core
}

impl PartialEq for Md3AdaptiveScaffold {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items && self.selected_index == other.selected_index
    }
}

impl Clone for Md3AdaptiveScaffold {
    fn clone(&self) -> Self {
        Self {
            motion_seen: Default::default(),
            metrics: self.metrics,
            strings: self.strings,
            id: WidgetId::next(),
            items: self.items.clone(),
            indicator_motion: iron_engine_core::core::animation::SpringTrack::new(
                self.selected_index as f32,
                md3_design::motion::SpringPreset::DefaultSpatial,
            ),
            reduced_motion: self.reduced_motion,
            animated_navigation: self.animated_navigation,
            style: self.style.clone(),
            allocated_width: None,
            layout_dirty: false,
            focused: false,
            selected_index: self.selected_index,
            content: None,
            child_node_ids: Vec::new(),
            status_height: 0.0,
            rtl: self.rtl,
            retained: RetainedContainer::new(),
            item_height_memo: Cell::new(None),
            nav: {
                let mut nav = nav_core(&self.items, self.selected_index, self.strings);
                nav.on_selected = self.nav.on_selected.clone();
                nav
            },
        }
    }
}

impl Md3AdaptiveScaffold {
    /// Creates the navigation with the given items.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(items: Vec<NavigationItem>) -> Self {
        let selected_index = items.iter().position(|i| i.is_selected).unwrap_or(0);
        Self {
            motion_seen: Default::default(),
            indicator_motion: iron_engine_core::core::animation::SpringTrack::new(
                selected_index as f32,
                md3_design::motion::SpringPreset::DefaultSpatial,
            ),
            reduced_motion: false,
            animated_navigation: true,
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            id: WidgetId::next(),
            selected_index: items.iter().position(|i| i.is_selected).unwrap_or(0),
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            allocated_width: None,
            layout_dirty: false,
            focused: false,
            nav: nav_core(&items, selected_index, UiStrings::of(Locale::default())),
            rtl: false,
            retained: RetainedContainer::new(),
            item_height_memo: Cell::new(None),
            items,
            content: None,
            child_node_ids: Vec::new(),
            status_height: 0.0,
        }
    }

    with_id_builder!();
    /// Replaces the destinations and marks the layout for redo.
    pub fn set_items(&mut self, items: Vec<NavigationItem>) {
        self.items = items;
        self.item_height_memo.set(None);
        if self.selected_index >= self.items.len() {
            self.selected_index = 0;
        }
        self.layout_dirty = true;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Replaces the destinations (builder).
    pub fn with_items(mut self, items: Vec<NavigationItem>) -> Self {
        self.set_items(items);
        self
    }

    /// Replaces the container style and marks the layout for redo.
    pub fn set_layout_style(&mut self, style: FlexDivStyle) {
        self.style = style;
        self.layout_dirty = true;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Navigation items.
    pub fn items(&self) -> &[NavigationItem] {
        &self.items
    }

    /// Index of the selected item.
    pub fn selected_index(&self) -> usize {
        self.selected_index
    }

    /// Layout style of the navigation.
    pub fn style(&self) -> &FlexDivStyle {
        &self.style
    }

    /// The container style to change in place; marks the layout for redo.
    pub fn style_mut(&mut self) -> &mut FlexDivStyle {
        self.layout_dirty = true;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        &mut self.style
    }

    /// Replaces the container style (builder).
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.set_layout_style(style);
        self
    }

    /// Replaces the content shown beside the destinations (`None` removes it).
    pub fn set_content(&mut self, content: Option<Box<dyn Widget>>) {
        match self.status_frame_mut() {
            Some(frame) => frame.set_content(content),
            None => self.content = content,
        }
        self.layout_dirty = true;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Docks `bar` at the very bottom of the scaffold, below the
    /// content and the bottom navigation, across the whole width. Without a
    /// status bar the scaffold is unchanged. Calling it again replaces the bar.
    pub fn with_status_bar(mut self, bar: Md3StatusBar) -> Self {
        match self.status_frame_mut() {
            Some(frame) => frame.set_bar(bar),
            None => {
                let content = self.content.take();
                self.content = Some(Box::new(StatusBarFrame::new(content, bar)));
            }
        }
        self.layout_dirty = true;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// The docked status bar, if any.
    pub fn status_bar(&self) -> Option<&Md3StatusBar> {
        self.content
            .as_ref()
            .and_then(|c| c.as_any().downcast_ref::<StatusBarFrame>())
            .and_then(StatusBarFrame::bar)
    }

    fn status_frame_mut(&mut self) -> Option<&mut StatusBarFrame> {
        self.content
            .as_mut()
            .and_then(|c| c.as_any_mut().downcast_mut::<StatusBarFrame>())
    }

    /// Turns the destination-change animation on or off.
    pub fn with_animated_navigation(mut self, enabled: bool) -> Self {
        self.animated_navigation = enabled;
        if !enabled {
            self.indicator_motion.snap_to(self.selected_index as f32);
        }
        self
    }

    /// Called with the destination index on every selection made by the user
    /// (click, arrows, Home/End, screen reader). Programmatic changes do not
    /// call it.
    pub fn with_on_select(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.set_on_select(callback);
        self
    }

    /// Alias of [`with_on_select`](Self::with_on_select) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(usize) + 'static) -> Self {
        self.with_on_select(callback)
    }

    /// Replaces the selection callback; see [`Self::with_on_select`].
    pub fn set_on_select(&mut self, callback: impl Fn(usize) + 'static) {
        self.nav.on_selected = Some(std::rc::Rc::new(callback));
    }

    /// Programmatic selection; does not call `on_select`.
    pub fn set_selected(&mut self, index: usize) {
        if index < self.items.len() {
            self.select(index);
        }
    }

    /// Sets the displayed content.
    pub fn with_content(mut self, content: impl Widget + 'static) -> Self {
        match self.status_frame_mut() {
            Some(frame) => frame.set_content(Some(Box::new(content))),
            None => self.content = Some(Box::new(content)),
        }
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Mode for a window size class.
    pub fn navigation_mode_for_size_class(&self, size_class: WindowSizeClass) -> NavigationMode {
        size_class.into()
    }

    /// Layout style of the root.
    pub fn root_flex_style(&self) -> FlexDivStyle {
        self.style.clone()
    }

    /// Uses the allocated container width, including embedded previews.
    /// Limits derived from `WindowSizeClass` (without duplicated 600/840).
    pub fn navigation_mode(&self, width: f32) -> NavigationMode {
        NavigationMode::from_width(width)
    }

    /// Size class of the last layout, from the width allocated to the
    /// scaffold (the same as [`Self::navigation_mode`]; 600/840 dp as
    /// `CssContext::size_class`). `None` before the first layout.
    pub fn size_class(&self) -> Option<WindowSizeClass> {
        self.allocated_width.map(WindowSizeClass::from_width)
    }

    fn navigation_width(&self, width: f32) -> f32 {
        match self.navigation_mode(width) {
            NavigationMode::BottomBar => width,
            NavigationMode::Rail => 84.0 + (self.metrics.text_scale() - 1.0).max(0.0) * 48.0,
            NavigationMode::Drawer => 200.0 + (self.metrics.text_scale() - 1.0).max(0.0) * 80.0,
        }
    }
    fn item_height(&self, width: f32) -> f32 {
        if let Some((bits, height)) = self.item_height_memo.get() {
            if bits == width.to_bits() {
                return height;
            }
        }
        let height = self.measure_item_height(width);
        self.item_height_memo.set(Some((width.to_bits(), height)));
        height
    }
    fn measure_item_height(&self, width: f32) -> f32 {
        let mode = self.navigation_mode(width);
        let label_width = match mode {
            NavigationMode::BottomBar => width / self.items.len().max(1) as f32 - 16.0,
            NavigationMode::Rail => self.navigation_width(width) - 16.0,
            NavigationMode::Drawer => self.navigation_width(width) - 56.0,
        }
        .max(1.0);
        let label = self.metrics.type_style(TypeRole::LabelMedium);
        let lines = self
            .items
            .iter()
            .map(|item| {
                wrap_lines_weighted(&item.label, label.size, label.weight, label_width).len()
            })
            .max()
            .unwrap_or(1);
        let base = match mode {
            NavigationMode::BottomBar => 72.0,
            NavigationMode::Rail => 64.0,
            NavigationMode::Drawer => 56.0,
        };
        (base + self.metrics.density().vertical_adjustment()).max(
            lines as f32 * label.line_height
                + 2.0 * self.metrics.padding(8.0)
                + if mode == NavigationMode::Drawer {
                    0.0
                } else {
                    32.0
                },
        )
    }
    /// Geometry shared by navigation input and painting.
    pub fn navigation_item_bounds(&self, rect: LayoutRect, index: usize) -> Option<LayoutRect> {
        (index < self.items.len()).then(|| self.item_bounds(rect, index))
    }
    /// Painted selection pill: the selected item, sliding with the indicator
    /// motion. Shared by painting and the focus ring.
    fn indicator_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if self.selected_index >= self.items.len() {
            return None;
        }
        let position = self
            .indicator_motion
            .value()
            .clamp(0.0, self.items.len().saturating_sub(1) as f32);
        let lo = position.floor() as usize;
        let start = self.item_bounds(rect, lo);
        let end = self.item_bounds(rect, (lo + 1).min(self.items.len() - 1));
        let fraction = position.fract();
        Some(LayoutRect::new(
            start.x + (end.x - start.x) * fraction,
            start.y + (end.y - start.y) * fraction,
            start.width,
            start.height,
        ))
    }
    fn item_bounds(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let h = self.item_height(rect.width);
        match self.navigation_mode(rect.width) {
            NavigationMode::BottomBar => LayoutRect::new(
                rect.x + index as f32 * rect.width / self.items.len().max(1) as f32,
                rect.y + (rect.height - h - self.status_height).max(0.0),
                rect.width / self.items.len().max(1) as f32,
                h,
            ),
            _ => LayoutRect::new(
                rect.x,
                rect.y + index as f32 * h,
                self.navigation_width(rect.width),
                h,
            ),
        }
    }
    fn select(&mut self, index: usize) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.selected_index = index;
        for (i, item) in self.items.iter_mut().enumerate() {
            item.is_selected = i == index;
        }
    }
    /// Stable ID of destination `index` in the accessibility tree.
    pub fn item_id(&self, index: usize) -> Option<WidgetId> {
        self.nav.ids.get(index).copied()
    }
    /// One ID per destination; new destinations get new IDs, old ones stay.
    fn sync_item_ids(&mut self) {
        let len = self.items.len();
        self.nav.ids.truncate(len);
        while self.nav.ids.len() < len {
            self.nav.ids.push(WidgetId::next());
        }
    }
    /// Moves `items`/`selected_index` (public fields) into the core before
    /// an event. Only runs on events, never per frame.
    fn sync_nav(&mut self) {
        self.sync_item_ids();
        let len = self.items.len();
        self.nav.destinations.truncate(len);
        let have = self.nav.destinations.len();
        for item in self.items.get(have..).unwrap_or_default() {
            self.nav
                .destinations
                .push(NavDestination::new(item.label.clone(), item.icon_path));
        }
        let selected = self.selected_index.min(len.saturating_sub(1));
        self.nav.selected = selected;
        self.nav.focus = selected;
    }
    /// Brings the selection from the core back to the public fields.
    fn apply_nav(&mut self) {
        if self.nav.selected != self.selected_index && self.nav.selected < self.items.len() {
            self.select(self.nav.selected);
        }
    }
    /// Layout style of the body.
    pub fn body_flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::row().with_flex_grow(1.0)
    }
}

impl Widget for Md3AdaptiveScaffold {
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let old_width = self.allocated_width;
        self.allocated_width = boxes.get(&self.id).map(|r| r.width);
        self.layout_dirty = false;
        let changed = old_width != self.allocated_width;
        if changed {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
        let child = self
            .content
            .as_mut()
            .is_some_and(|c| c.prepare_layout(boxes));
        changed || child
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        // The destinations, with the current one as the active descendant.
        // `Navigation` role with `selected` buttons, like the `NavCore`
        // of the bar, the rail and the drawer.
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::Navigation,
            rect,
        )
        .with_label(self.strings.navigation)
        .with_value(
            self.items
                .get(self.selected_index)
                .map_or(self.strings.none_value, |item| item.label.as_str()),
        )
        .with_focusable(self.is_focusable())
        .with_focused(self.focused);
        node.active_descendant = self.nav.ids.get(self.selected_index).copied();
        Some(node)
    }
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        self.items
            .iter()
            .zip(&self.nav.ids)
            .enumerate()
            .map(|(i, (item, id))| {
                iron_engine_core::core::accessibility::AccessibleNode::new(
                    *id,
                    iron_engine_core::core::accessibility::AccessibilityRole::Button,
                    self.item_bounds(rect, i),
                )
                .with_label(item.label.clone())
                .with_focusable(true)
                .with_selected(i == self.selected_index)
            })
            .collect()
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(self.children())
    }
    fn tick_idle(&self) -> bool {
        !self.indicator_motion.is_active() && self.retained.idle(self.children())
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.indicator_motion.set_motion(&ctx.motion);
        if self.metrics != ctx.ui_metrics {
            self.item_height_memo.set(None);
        }
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if !std::ptr::eq(self.nav.strings, self.strings) {
            self.nav.strings = self.strings;
            self.nav.name = self.strings.navigation.to_owned();
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        self.rtl = ctx.is_rtl();
        self.sync_item_ids();
        let mut style = self.root_flex_style();
        let width = self.allocated_width.unwrap_or(ctx.viewport_width);
        let bottom_bar =
            self.navigation_mode(self.allocated_width.unwrap_or(0.0)) == NavigationMode::BottomBar;
        let nav_space = if bottom_bar {
            self.item_height(width)
        } else {
            self.navigation_width(width)
        };
        let status_height = self.status_bar().map_or(0.0, |bar| bar.height_in(ctx));
        if self.status_height != status_height {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.status_height = status_height;
        match self.status_frame_mut() {
            // The frame takes the navigation padding (plus the bar), so
            // the docked bar can span the whole scaffold at the very bottom.
            Some(frame) => {
                let (left, bottom) = if bottom_bar {
                    (0.0, nav_space)
                } else {
                    (nav_space, 0.0)
                };
                frame.set_padding(left, bottom + status_height);
                if bottom_bar {
                    style.padding_bottom = CssValue::Dp(0.0);
                } else {
                    style.padding_left = CssValue::Dp(0.0);
                }
            }
            None if bottom_bar => style.padding_bottom = CssValue::Dp(nav_space),
            None => style.padding_left = CssValue::Dp(nav_space),
        }
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            RetainedContainer::children_key(self.children()).hash(&mut hasher);
            self.items.len().hash(&mut hasher);
            for item in &self.items {
                item.label.hash(&mut hasher);
            }
            width.to_bits().hash(&mut hasher);
            self.allocated_width.map(f32::to_bits).hash(&mut hasher);
            status_height.to_bits().hash(&mut hasher);
            hasher.finish()
        };
        if self.retained.clean(self.children()) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        if let Some(c) = &mut self.content {
            self.child_node_ids.push(c.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_node_ids);
        self.retained.record(engine, start, node, ctx, &style, key)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            bg_color: theme
                .slot(md3_design::StyleSlot::Surface, rect.height)
                .fill
                .to_linear_f32_rgba(),
            ..Default::default()
        });
        if let Some(r) = self.indicator_rect(rect) {
            let look = iron_controls::widget_kit::style::resolve(
                theme,
                md3_design::app_style::StyleSlot::NavigationIndicator,
                &iron_controls::widget_kit::style::StyleOverride::NONE,
                r.height,
            );
            out.push(iron_controls::widget_kit::style::paint_surface(
                theme,
                &look,
                r,
                clip.intersect(r),
                1.0,
            ));
        }
    }
    fn is_focusable(&self) -> bool {
        !self.items.is_empty()
    }
    /// The ring follows the selected destination's 16dp pill (selection
    /// follows focus), not the whole scaffold box.
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        match self.indicator_rect(rect) {
            Some(item) => iron_engine_core::core::widget::FocusRing::slot_with(
                theme,
                item,
                md3_design::app_style::StyleSlot::NavigationIndicator,
                &md3_design::app_style::StyleOverride::NONE,
            ),
            None => iron_engine_core::core::widget::FocusRing::role(
                theme,
                rect,
                md3_design::tokens::CornerRole::ExtraSmall,
                md3_design::shape::CornerSides::All,
            ),
        }
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        for (i, item) in self.items.iter().enumerate() {
            let r = self.item_bounds(rect, i);
            let color = theme.scheme().on_surface.to_linear_f32_rgba();
            let c = clip.intersect(r).to_array();
            let drawer = self.navigation_mode(rect.width) == NavigationMode::Drawer;
            out.push(iron_engine_core::core::widget::TextDrawCommand::icon(
                item.icon_path,
                r.x + 12.0,
                r.y + 8.0,
                24,
                color,
                c,
            ));
            let left = if drawer { 44.0 } else { 8.0 };
            let width = (r.width - left - 8.0).max(1.0);
            let label = self.metrics.type_style(TypeRole::LabelMedium);
            let lines = wrap_lines_weighted(&item.label, label.size, label.weight, width);
            let lh = label.line_height;
            let top = if drawer {
                r.y + (r.height - lines.len() as f32 * lh) * 0.5
            } else {
                r.y + 36.0
            };
            for (line_index, line) in lines.iter().enumerate() {
                let x = if drawer {
                    r.x + left
                } else {
                    r.x + (r.width - TextLayout::shape_styled(line, &label).width) * 0.5
                };
                out.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                    line,
                    x,
                    top + (line_index as f32 + 0.5) * lh + baseline_offset(label.size),
                    &label,
                    color,
                    c,
                ));
            }
        }
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        use iron_engine_core::js::events::DomEventKind;
        // Focus, selection and the indicator target change what is painted.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            // Activation/focus of a destination by the screen reader: always
            // selects, whether it activates or not.
            DomEventKind::AccessibilityItem { target, .. } => {
                self.sync_nav();
                match self.nav.ids.iter().position(|id| *id == target) {
                    Some(index) if index < self.items.len() => {
                        self.nav.activate(index);
                        self.apply_nav();
                        EventResponse::Consumed
                    }
                    _ => EventResponse::Ignored,
                }
            }
            DomEventKind::Click => {
                self.sync_nav();
                let rects: Vec<LayoutRect> = (0..self.items.len())
                    .map(|i| self.item_bounds(rect, i))
                    .collect();
                let response = self
                    .nav
                    .handle(event, &rects, KEY_LEFT, KEY_RIGHT)
                    .unwrap_or(EventResponse::Ignored);
                self.apply_nav();
                response
            }
            // Arrows (both of each axis), Home and End; selection follows focus.
            // Enter/Space and pointer (no visual state here) are left out.
            DomEventKind::KeyDown { .. } => {
                let (prev, next) = match key_code(event) {
                    Some(KEY_UP | KEY_DOWN) => (KEY_UP, KEY_DOWN),
                    Some(KEY_LEFT | KEY_RIGHT | KEY_HOME | KEY_END) => (KEY_LEFT, KEY_RIGHT),
                    _ => return EventResponse::Ignored,
                };
                self.sync_nav();
                let before = self.nav.focus;
                // In RTL, Left advances; only the horizontal arrows mirror.
                let rtl = self.rtl && matches!(key_code(event), Some(KEY_LEFT | KEY_RIGHT));
                let response = self
                    .nav
                    .handle_mirrored(event, &[], prev, next, rtl)
                    .unwrap_or(EventResponse::Ignored);
                if response == EventResponse::Consumed {
                    let focus = self.nav.focus;
                    if focus != before {
                        self.nav.activate(focus);
                    }
                }
                self.apply_nav();
                response
            }
            _ => EventResponse::Ignored,
        }
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        if let Some(r) = boxes.get(&self.id) {
            let old = self.navigation_mode(self.allocated_width.unwrap_or(0.0));
            if self.allocated_width != Some(r.width) {
                self.retained
                    .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            }
            self.allocated_width = Some(r.width);
            self.layout_dirty |= old != self.navigation_mode(r.width);
        }
        if let Some(content) = &mut self.content {
            content.update_layout_boxes(boxes);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        let target = self.selected_index.min(self.items.len().saturating_sub(1)) as f32;
        if self.reduced_motion || !self.animated_navigation {
            self.indicator_motion.snap_to(target);
        } else {
            self.indicator_motion.set_target(target);
        }
        self.indicator_motion.tick(dt);
        let dirty = std::mem::take(&mut self.layout_dirty);
        let content = self
            .content
            .as_mut()
            .is_some_and(|c| iron_engine_core::core::widget::tick_child(c.as_mut(), dt));
        dirty || content || self.indicator_motion.is_active()
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.reduced_motion = reduced;
        if reduced {
            self.indicator_motion
                .snap_to(self.selected_index.min(self.items.len().saturating_sub(1)) as f32);
        }
        if let Some(content) = &mut self.content {
            content.set_reduced_motion(reduced);
        }
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.content
            .as_ref()
            .map_or(&[], |c| std::slice::from_ref(c))
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.content
            .as_mut()
            .map_or(&mut [], |c| std::slice::from_mut(c))
    }
}

/// The scaffold content and its status bar, docked at the very bottom
/// (below the content and the bottom navigation). Created by
/// [`Md3AdaptiveScaffold::with_status_bar`]; the scaffold moves its navigation
/// padding here so the bar can span the whole width.
#[derive(Debug)]
struct StatusBarFrame {
    id: WidgetId,
    has_content: bool,
    /// `[content, bar]`, or `[bar]` without content.
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    padding_left: f32,
    padding_bottom: f32,
    retained: RetainedContainer,
}

impl StatusBarFrame {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(content: Option<Box<dyn Widget>>, mut bar: Md3StatusBar) -> Self {
        bar.set_docked(true);
        let has_content = content.is_some();
        let mut children: Vec<Box<dyn Widget>> = content.into_iter().collect();
        children.push(Box::new(bar));
        Self {
            id: WidgetId::next(),
            has_content,
            children,
            child_node_ids: Vec::new(),
            padding_left: 0.0,
            padding_bottom: 0.0,
            retained: RetainedContainer::new(),
        }
    }

    /// Navigation padding the scaffold hands to the frame.
    fn set_padding(&mut self, left: f32, bottom: f32) {
        if self.padding_left != left || self.padding_bottom != bottom {
            self.retained.mark(Dirty::LAYOUT);
        }
        self.padding_left = left;
        self.padding_bottom = bottom;
    }

    fn bar(&self) -> Option<&Md3StatusBar> {
        self.children
            .last()
            .and_then(|bar| bar.as_any().downcast_ref::<Md3StatusBar>())
    }

    fn set_bar(&mut self, mut bar: Md3StatusBar) {
        bar.set_docked(true);
        self.children.pop();
        self.children.push(Box::new(bar));
        self.retained.mark(Dirty::LAYOUT);
    }

    fn set_content(&mut self, content: Option<Box<dyn Widget>>) {
        if self.has_content {
            self.children.remove(0);
        }
        self.has_content = content.is_some();
        if let Some(content) = content {
            self.children.insert(0, content);
        }
        self.retained.mark(Dirty::LAYOUT);
    }
}

impl Widget for StatusBarFrame {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_container!(retained, children);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_flex_grow(1.0)
            .with_padding(0.0, 0.0, self.padding_bottom, self.padding_left);
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let node = child.laid_out(engine, ctx);
            self.child_node_ids.push(node);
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
