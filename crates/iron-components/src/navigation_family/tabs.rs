//! # Material 3 Tabs
//!
//! Primary and secondary tabs, independent of the docking tab bar.
//! The indicator runs between tabs with an Expressive spring; arrows, Home and End
//! switch the tab; the row scrolls horizontally when the tabs do not fit.

use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleNode, AccessibleOrientation,
};
use iron_engine_core::core::dirty::{Dirty, Retained, RetainedContainer};
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, HostWake, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::Affine2;

use iron_controls::widget_kit::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    styled_label_command, styled_text_width, symbol_command, ExpressiveSpring, InteractionFlags,
};

use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, VariantMode};

const ICON: u32 = 24;
// Keys that close the focused tab (Delete, from `iron-widget-kit`; W with Ctrl).
use iron_controls::widget_kit::expressive_support::KEY_DELETE;
const KEY_W: u32 = vk::W;
/// Minimum tab width of a scrollable row (Compose `ScrollableTabRow`).
pub const SCROLLABLE_TAB_MIN_WIDTH: f32 = md3_design::ComponentMetrics::MATERIAL3
    .tabs
    .scrollable_min_width;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Visual variant of the tabs.
pub enum TabsVariant {
    #[default]
    /// Primary tabs, for the main navigation level.
    Primary,
    /// Secondary tabs, for subsections.
    Secondary,
}

/// Tab density. Composes with the two [`TabsVariant`]s and may gain
/// other values without breaking users (`#[non_exhaustive]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum TabsDensity {
    /// Material 3 tabs (48 dp, or 64 dp with the icon above the label).
    #[default]
    Standard,
    /// Editor tabs: height of the docking tab bar (36 dp), label in
    /// `LabelMedium`, icon always beside the label, width from the content and
    /// small indicator (the same as docking).
    Compact,
}

#[derive(Debug, Clone, PartialEq)]
/// Tab with a label and an optional icon.
pub struct TabItem {
    /// Tab label.
    pub label: String,
    /// Optional tab icon.
    pub icon: Option<&'static str>,
    /// Material symbol of the tab, drawn in place of `icon` with the embedded font.
    pub symbol: Option<char>,
    /// The tab has the close button (X), like `PanelMetadata::closable`.
    pub closable: bool,
    /// The tab has unsaved changes, like `PanelMetadata::is_dirty`:
    /// a dot takes the place of the X while the tab is not under the pointer.
    pub dirty: bool,
}

impl TabItem {
    /// Creates a tab with the given label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            symbol: None,
            closable: false,
            dirty: false,
        }
    }

    /// Shows the close button (X) on the tab (builder). The X appears on
    /// hover, on keyboard focus and on the selected tab without changes; closing
    /// calls [`Md3Tabs::with_on_close`].
    pub fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Marks the tab as modified (builder): a dot in place of the X
    /// while the tab is not under the pointer; the screen reader announces
    /// "Modified".
    pub fn with_dirty(mut self, dirty: bool) -> Self {
        self.dirty = dirty;
        self
    }

    /// Material symbol by name (e.g. `"home"`); `icon` stays as a fallback.
    pub fn with_symbol(mut self, name: &str) -> Self {
        self.symbol = md3_icons::find_symbol(name).map(|s| s.codepoint);
        self
    }

    /// Sets the tab icon (builder).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Row of tabs (role tab list). `on_selected` fires once per user change.
pub struct Md3Tabs {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Id of the tabs widget.
    pub id: WidgetId,
    /// Accessible name of the tab list.
    pub name: String,
    /// Visual variant of the tabs.
    pub variant: TabsVariant,
    /// Tells whether the tabs are disabled.
    pub disabled: bool,
    tabs: Vec<TabItem>,
    tab_ids: Vec<WidgetId>,
    selected: usize,
    scroll: f32,
    reveal_pending: bool,
    indicator: ExpressiveSpring,
    focused: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    on_selected: Option<Rc<dyn Fn(usize)>>,
    /// Manual activation (arrows move focus, Enter/Space selects).
    manual: bool,
    /// Tab holding keyboard focus; equals `selected` in automatic mode.
    focus_index: usize,
    /// Panel each tab controls (`aria-controls`), by index.
    controls: Vec<WidgetId>,
    /// Retained layout and tick scheduling. Every method that
    /// changes state marks it; the public fields are compared with `public`.
    retained: Retained,
    /// Last seen `(variant, disabled)`: public fields, so a write to them is
    /// caught (and marked) the next time the scheduler or the layout asks.
    public: std::cell::Cell<(TabsVariant, bool)>,
    /// Text direction of the last layout; in RTL the horizontal
    /// arrows swap direction.
    rtl: bool,
    /// Laid out in a touch window (size class Compact).
    touch: bool,
    /// Style of the tabs symbol font.
    pub symbol_style: md3_icons::MaterialSymbolStyle,
    /// Density (default or compact, editor).
    density: TabsDensity,
    /// Semantic ids of the close buttons, in tab order.
    close_ids: Vec<WidgetId>,
    /// Called with the index of the tab the user asked to close.
    on_close: Option<Rc<dyn Fn(usize)>>,
    /// Tab whose X is under the pointer.
    hovered_close: Option<usize>,
    /// Tab whose X was pressed.
    pressed_close: Option<usize>,
    /// Tabs bound to a signal (the `KeyedList` pattern).
    items: Option<Bind<Vec<TabItem>>>,
    /// Locale texts of the last layout (pt-BR until the first one).
    strings: &'static UiStrings,
    /// Per-instance changes over the theme's `Tab` slot.
    style: StyleOverride,
    /// Style of the interaction state of each tab; the fade follows the tab
    /// under the pointer or the keyboard.
    fade: ItemFade<usize>,
}

/// Swaps Left and Right when the direction is RTL.
fn mirror_horizontal(key: KeyCode, rtl: bool) -> KeyCode {
    match (key, rtl) {
        (KeyCode::ArrowLeft, true) => KeyCode::ArrowRight,
        (KeyCode::ArrowRight, true) => KeyCode::ArrowLeft,
        _ => key,
    }
}

impl std::fmt::Debug for Md3Tabs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Tabs")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("variant", &self.variant)
            .field("tabs", &self.tabs)
            .field("selected", &self.selected)
            .field("scroll", &self.scroll)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3Tabs {
    /// `name` is the tab list's accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, tabs: Vec<TabItem>, variant: TabsVariant) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            name: name.into(),
            variant,
            disabled: false,
            tab_ids: tabs.iter().map(|_| WidgetId::next()).collect(),
            close_ids: tabs.iter().map(|_| WidgetId::next()).collect(),
            tabs,
            selected: 0,
            scroll: 0.0,
            reveal_pending: true,
            indicator: ExpressiveSpring::new(0.0, SpringPreset::DefaultSpatial, 0.001),
            focused: false,
            hovered: None,
            pressed: None,
            on_selected: None,
            manual: false,
            focus_index: 0,
            controls: Vec::new(),
            retained: Retained::new(),
            public: std::cell::Cell::new((variant, false)),
            rtl: false,
            touch: false,
            symbol_style: md3_icons::MaterialSymbolStyle::Outlined,
            density: TabsDensity::Standard,
            on_close: None,
            hovered_close: None,
            pressed_close: None,
            items: None,
            strings: UiStrings::of(Locale::default()),
            style: StyleOverride::NONE,
            fade: ItemFade::default(),
        }
    }

    with_id_builder!();
    iron_controls::style_override_builders!();

    /// Pointer and keyboard flags of tab `i`.
    fn tab_flags(&self, i: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(i),
            pressed: self.pressed == Some(i),
            focused: self.focused && self.focus_index == i,
        }
    }

    /// The interaction state of tab `i`.
    fn tab_state(&self, i: usize) -> InteractionState {
        self.tab_flags(i).interaction(
            self.disabled,
            InteractionState::REST.selected(i == self.selected),
        )
    }

    /// The tab the pointer or the keyboard is on, with its state.
    fn hot_tab(&self) -> Option<(usize, InteractionState)> {
        if self.disabled {
            return None;
        }
        let focus = (self.focused && iron_engine_core::core::interaction::focus_visible())
            .then_some(self.focus_index);
        let i = self.pressed.or(self.hovered).or(focus)?;
        (i < self.tabs.len()).then(|| (i, self.tab_state(i)))
    }

    /// What tab `i` paints, `height` dp tall: no container and `content` by
    /// itself, with the theme's `Tab` slot, the instance style and the style
    /// of its interaction state on top.
    fn tab_look(
        &self,
        theme: &ThemeManager,
        i: usize,
        height: f32,
        content: Argb,
    ) -> (OwnLook, StateMix) {
        let slot = StyleSlot::Tab;
        let mix = self
            .fade
            .mix(theme, slot, &self.style, height, i, || self.tab_state(i));
        let own = OwnLook {
            fill: Argb::TRANSPARENT,
            border: None,
            elevation: md3_design::tokens::Elevation::Level0,
            radii: [0.0; 4],
            content,
        };
        let mode = VariantMode::of(self.disabled, i == self.selected);
        (
            own.styled(theme, slot, &self.style, mode, height, &mix),
            mix,
        )
    }

    /// Tab density (builder). [`TabsDensity::Compact`] gives 36 dp editor
    /// tabs; composes with both variants.
    pub fn with_density(mut self, density: TabsDensity) -> Self {
        self.set_density(density);
        self
    }

    /// Changes the density and marks the row for relayout, but only if it changed.
    pub fn set_density(&mut self, density: TabsDensity) {
        if self.density != density {
            self.density = density;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Current density.
    pub fn density(&self) -> TabsDensity {
        self.density
    }

    /// Called with the index of the tab the user asked to close (X,
    /// Delete or Ctrl+W on the focused tab, or the screen reader action). The
    /// tabs do not remove themselves, as in docking: the app removes the tab from the
    /// list (for example in the signal of [`with_items_signal`](Self::with_items_signal)).
    pub fn with_on_close(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_close = Some(Rc::new(callback));
        self
    }

    /// Tabs bound to a `Signal<Vec<TabItem>>` (or another `Prop`), following the
    /// `KeyedList` pattern: when the value changes, the row updates in the
    /// same widget, without rebuilding the tree. Tabs that remain (same
    /// label) keep their id and the selection follows them.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_items_signal(mut self, items: impl Into<Prop<Vec<TabItem>>>) -> Self {
        let items: Prop<Vec<TabItem>> = items.into();
        let (initial, bind) = items.into_parts();
        self.items = bind.map(|b| b.marking(self.retained.flags().clone(), Dirty::ALL));
        self.set_tabs(initial);
        self
    }

    /// Replaces the tabs, keeping the id of those that remain (by label) and the
    /// selection on the same tab when it remains.
    fn set_tabs(&mut self, tabs: Vec<TabItem>) {
        if tabs == self.tabs {
            return;
        }
        let selected_id = self.tab_ids.get(self.selected).copied();
        let mut old: Vec<Option<(String, WidgetId, WidgetId)>> = self
            .tabs
            .iter()
            .zip(self.tab_ids.iter().zip(&self.close_ids))
            .map(|(t, (id, close))| Some((t.label.clone(), *id, *close)))
            .collect();
        let (mut ids, mut closes) = (Vec::new(), Vec::new());
        for tab in &tabs {
            let kept = old
                .iter_mut()
                .find(|o| o.as_ref().is_some_and(|(label, ..)| *label == tab.label))
                .and_then(Option::take);
            let (id, close) = kept.map_or_else(
                || (WidgetId::next(), WidgetId::next()),
                |(_, id, close)| (id, close),
            );
            ids.push(id);
            closes.push(close);
        }
        let last = tabs.len().saturating_sub(1);
        self.selected = selected_id
            .and_then(|id| ids.iter().position(|i| *i == id))
            .unwrap_or(self.selected.min(last));
        self.focus_index = self.selected;
        self.tabs = tabs;
        self.tab_ids = ids;
        self.close_ids = closes;
        self.hovered = None;
        self.pressed = None;
        self.hovered_close = None;
        self.pressed_close = None;
        self.reveal_pending = true;
        self.retained.mark(Dirty::ALL);
    }

    /// Compact (editor) tabs.
    fn compact(&self) -> bool {
        self.density == TabsDensity::Compact
    }

    /// Place of the X (or the dot) at the end of the tab: 48 dp touch target,
    /// centered on the row; on compact tabs it extends beyond their height.
    fn slot_rect(&self, tab: LayoutRect) -> LayoutRect {
        let size = self.metrics.components().touch_target;
        let x = if self.rtl {
            tab.x
        } else {
            tab.x + tab.width - size
        };
        LayoutRect::new(x, tab.y + (tab.height - size) * 0.5, size, size)
    }

    fn has_slot(tab: &TabItem) -> bool {
        tab.closable || tab.dirty
    }

    /// The tab is under the pointer or has keyboard focus.
    fn hot(&self, i: usize) -> bool {
        self.hovered == Some(i) || (self.focused && self.focus_index == i)
    }

    /// The X appears: closable tab on hover, on focus, or selected without changes.
    fn shows_close(&self, i: usize) -> bool {
        self.tabs.get(i).is_some_and(|t| {
            t.closable && !self.disabled && (self.hot(i) || (i == self.selected && !t.dirty))
        })
    }

    /// The changes dot appears where the X does not.
    fn shows_dot(&self, i: usize) -> bool {
        self.tabs.get(i).is_some_and(|t| t.dirty) && !self.shows_close(i)
    }

    /// Touch target (48 dp) of the X of tab `index` when the X appears; on
    /// compact tabs it extends beyond the 36 dp row.
    pub fn close_rect(&self, rect: LayoutRect, index: usize) -> Option<LayoutRect> {
        if !self.shows_close(index) {
            return None;
        }
        self.tab_rects(rect).get(index).map(|r| self.slot_rect(*r))
    }

    /// Closable tab whose X place contains the point (so hover reaches the X
    /// also through the part of the target that extends beyond the compact row).
    fn slot_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        self.tab_rects(rect)
            .iter()
            .zip(&self.tabs)
            .position(|(r, t)| t.closable && self.slot_rect(*r).contains_point(x, y))
            .filter(|_| x >= rect.x && x <= rect.x + rect.width)
    }

    /// Tab whose visible X is under the point.
    fn close_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        (0..self.tabs.len()).find(|&i| {
            self.close_rect(rect, i)
                .is_some_and(|r| r.contains_point(x, y))
                && x >= rect.x
                && x <= rect.x + rect.width
        })
    }

    /// User request to close tab `index` (only if it is closable).
    fn close_by_user(&mut self, index: usize) -> EventResponse {
        if self.disabled || !self.tabs.get(index).is_some_and(|t| t.closable) {
            return EventResponse::Ignored;
        }
        if let Some(cb) = &self.on_close {
            cb(index);
        }
        EventResponse::Consumed
    }

    /// Marks the row when a public field was written since it was last seen.
    fn sync_public(&self) {
        let now = (self.variant, self.disabled);
        if self.public.get() != now {
            self.public.set(now);
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Changes the accessible name of the tab list.
    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.name != name {
            self.name = name;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Changes the accessible name (builder).
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.set_name(name);
        self
    }

    /// Changes the visual variant and marks the row for relayout, but only if it changed.
    pub fn set_variant(&mut self, variant: TabsVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Changes the visual variant (builder).
    pub fn with_variant(mut self, variant: TabsVariant) -> Self {
        self.set_variant(variant);
        self
    }

    /// Enables or disables the tabs and marks the row for relayout, but only if it changed.
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Sets the selected tab by index (builder).
    pub fn with_selected(mut self, index: usize) -> Self {
        self.selected = index.min(self.tabs.len().saturating_sub(1));
        self.focus_index = self.selected;
        self.indicator.snap_to(self.selected as f32);
        self
    }

    with_disabled_builder!(
        /// Sets whether the tabs are disabled (builder).
        field disabled
    );

    /// Sets the callback called with the index of the selected tab (builder).
    pub fn with_on_selected(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_selected = Some(Rc::new(callback));
        self
    }

    /// Alias of [`with_on_selected`](Self::with_on_selected) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(usize) + 'static) -> Self {
        self.with_on_selected(callback)
    }

    /// Manual activation (APG tabs). Arrows, Home and End only move
    /// the keyboard focus between tabs; Enter or Space selects the focused tab.
    /// The default (automatic) selects on every arrow.
    pub fn with_manual_activation(mut self, manual: bool) -> Self {
        self.manual = manual;
        self
    }

    /// Tells whether activation is manual (arrows move focus and Enter/Space select).
    pub fn is_manual_activation(&self) -> bool {
        self.manual
    }

    /// The tab holding keyboard focus (the selected one unless manual
    /// activation moved it).
    pub fn focused_index(&self) -> usize {
        self.focus_index
    }

    /// Ids of the panels the tabs control, by index (`controls` of each
    /// `Tab` node). [`Md3Tabs::with_panels`] fills it.
    pub fn with_controls(mut self, panels: Vec<WidgetId>) -> Self {
        self.controls = panels;
        self
    }

    /// Tabs with one panel per tab; only the active panel is laid out
    /// and exposed to accessibility. See [`Md3TabView`].
    pub fn with_panels(self, panels: Vec<Box<dyn Widget>>) -> Md3TabView {
        Md3TabView::new(self, panels)
    }

    /// Tabs of the set.
    pub fn tabs(&self) -> &[TabItem] {
        &self.tabs
    }

    /// Widget ids of each tab.
    pub fn tab_ids(&self) -> &[WidgetId] {
        &self.tab_ids
    }

    /// Index of the selected tab.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Programmatic selection; animates the indicator, no callback.
    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.selected = index;
            self.focus_index = index;
            self.reveal_pending = true;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Current (possibly animating) indicator position in tab units.
    pub fn indicator_position(&self) -> f32 {
        self.indicator.value()
    }

    /// Current horizontal offset of the scrollable tab row.
    pub fn scroll_offset(&self) -> f32 {
        self.scroll
    }

    fn stacked_icons(&self) -> bool {
        !self.compact()
            && self.variant == TabsVariant::Primary
            && self
                .tabs
                .iter()
                .any(|t| t.icon.is_some() || t.symbol.is_some())
    }

    /// Style of the tabs symbol font (default Outlined).
    pub fn with_symbol_style(mut self, style: md3_icons::MaterialSymbolStyle) -> Self {
        self.symbol_style = style;
        self
    }

    /// Height of the tab row, in dp.
    pub fn row_height(&self) -> f32 {
        if self.compact() {
            // The same height as the docking tab bar. In a
            // touch window (size class Compact) the editor tabs take a
            // touch target, as the docking bar does.
            let floor = if self.touch {
                self.metrics.components().touch_target
            } else {
                0.0
            };
            self.metrics.components().dock.tab_bar_height.max(floor)
        } else if self.stacked_icons() {
            (64.0 + self.metrics.density().vertical_adjustment()).max(
                ICON as f32
                    + 2.0
                    + self.metrics.text_height(20.0)
                    + 2.0 * self.metrics.padding(8.0),
            )
        } else {
            self.metrics
                .row_height(self.metrics.components().touch_target, 20.0, 14.0)
        }
    }

    /// Tabs component metrics of the theme.
    fn sizes(&self) -> &md3_design::TabsMetrics {
        &self.metrics.components().tabs
    }

    /// Label style: `TitleSmall` (M3) or `LabelMedium` on the compact tabs,
    /// like the docking tabs.
    fn label_style(&self) -> iron_engine_core::core::metrics::TypeStyle {
        self.metrics.type_style(if self.compact() {
            TypeRole::LabelMedium
        } else {
            TypeRole::TitleSmall
        })
    }

    /// Lateral padding of the tab content.
    fn padding(&self) -> f32 {
        if self.compact() {
            12.0
        } else {
            self.sizes().padding
        }
    }

    fn content_width(&self, tab: &TabItem) -> f32 {
        let label = styled_text_width(&tab.label, &self.label_style());
        if tab.icon.is_none() && tab.symbol.is_none() {
            label
        } else if !self.stacked_icons() {
            label + ICON as f32 + 8.0
        } else {
            label.max(ICON as f32)
        }
    }

    fn natural_widths(&self) -> Vec<f32> {
        let slot = self.metrics.components().touch_target;
        self.tabs
            .iter()
            .map(|t| {
                // The place of the X (48 dp) takes the padding at the end of the tab.
                let end = if Self::has_slot(t) {
                    slot
                } else {
                    self.padding()
                };
                let width = self.content_width(t) + self.padding() + end;
                if self.compact() {
                    width
                } else {
                    width.max(self.sizes().scrollable_min_width)
                }
            })
            .collect()
    }

    /// Label and icon area: the tab without the place of the X.
    fn content_rect(&self, tab: &TabItem, r: LayoutRect) -> LayoutRect {
        if !Self::has_slot(tab) {
            return r;
        }
        let slot = self.metrics.components().touch_target.min(r.width);
        // The label is centered in the remaining space, with the start padding.
        let pad = self.padding();
        let width = (r.width - slot + pad).max(0.0).min(r.width);
        if self.rtl {
            LayoutRect::new(r.x + r.width - width, r.y, width, r.height)
        } else {
            LayoutRect::new(r.x, r.y, width, r.height)
        }
    }

    /// True when the tabs do not fit `width` and the row scrolls.
    pub fn is_scrollable(&self, width: f32) -> bool {
        self.natural_widths().iter().sum::<f32>() > width + 0.5
    }

    fn max_scroll(&self, rect: LayoutRect) -> f32 {
        if self.is_scrollable(rect.width) {
            (self.natural_widths().iter().sum::<f32>() - rect.width).max(0.0)
        } else {
            0.0
        }
    }

    /// Tab rectangles in layout coordinates, already shifted by the scroll.
    pub fn tab_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let n = self.tabs.len();
        if n == 0 {
            return Vec::new();
        }
        // Compact tabs have the width of the content, from the start.
        // In RTL the first tab sits at the right edge and the
        // scroll counts from there (the geometry below is mirrored; the
        // scroll value keeps its meaning: distance from the start edge).
        let rtl = self.rtl;
        if self.compact() || self.is_scrollable(rect.width) {
            let scroll = self.scroll.clamp(0.0, self.max_scroll(rect));
            let mut x = if rtl {
                rect.x + rect.width + scroll
            } else {
                rect.x - scroll
            };
            self.natural_widths()
                .into_iter()
                .map(|w| {
                    if rtl {
                        x -= w;
                        LayoutRect::new(x, rect.y, w, rect.height)
                    } else {
                        let r = LayoutRect::new(x, rect.y, w, rect.height);
                        x += w;
                        r
                    }
                })
                .collect()
        } else {
            let w = rect.width / n as f32;
            (0..n)
                .map(|i| {
                    let x = if rtl {
                        rect.x + rect.width - w * (i + 1) as f32
                    } else {
                        rect.x + w * i as f32
                    };
                    LayoutRect::new(x, rect.y, w, rect.height)
                })
                .collect()
        }
    }

    /// Indicator rectangle at the current spring position.
    pub fn indicator_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        let rects = self.tab_rects(rect);
        let last = rects.len().checked_sub(1)?;
        let p = self.indicator.value().clamp(0.0, last as f32);
        let a = p.floor() as usize;
        let b = (a + 1).min(last);
        let t = p - a as f32;
        let (Some(&ra), Some(&rb)) = (rects.get(a), rects.get(b)) else {
            return None;
        };
        let lerp = |x: f32, y: f32| x + (y - x) * t;
        if self.compact() {
            // The small indicator of the docking tabs, below the tab.
            let h = self.metrics.components().tab_chrome.indicator;
            let (x, w) = (lerp(ra.x, rb.x), lerp(ra.width, rb.width));
            return Some(LayoutRect::new(
                x + 8.0,
                rect.y + rect.height - h,
                (w - 16.0).max(0.0),
                h,
            ));
        }
        Some(match self.variant {
            TabsVariant::Secondary => LayoutRect::new(
                lerp(ra.x, rb.x),
                rect.y + rect.height - self.sizes().secondary_indicator,
                lerp(ra.width, rb.width),
                self.sizes().secondary_indicator,
            ),
            TabsVariant::Primary => {
                let (Some(tab_a), Some(tab_b)) = (self.tabs.get(a), self.tabs.get(b)) else {
                    return None;
                };
                let wa = self
                    .content_width(tab_a)
                    .max(self.sizes().indicator_min_width);
                let wb = self
                    .content_width(tab_b)
                    .max(self.sizes().indicator_min_width);
                let width = lerp(wa, wb);
                let center = lerp(ra.x + ra.width * 0.5, rb.x + rb.width * 0.5);
                LayoutRect::new(
                    center - width * 0.5,
                    rect.y + rect.height - self.sizes().primary_indicator,
                    width,
                    self.sizes().primary_indicator,
                )
            }
        })
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        // A finger reaches the row past its edges (`touch_area`): a press
        // there belongs to the tab above or below it.
        let reach = if iron_engine_core::js::events::pointer_is_touch() {
            iron_engine_core::core::interaction::touch_area(rect)
        } else {
            rect
        };
        if !reach.contains_point(x, y) {
            return None;
        }
        let y = y.clamp(rect.y, rect.y + (rect.height - 0.5).max(0.0));
        self.tab_rects(rect)
            .iter()
            .position(|r| r.contains_point(x, y))
    }

    fn reveal(&mut self, rect: LayoutRect) {
        self.reveal_pending = false;
        if !self.is_scrollable(rect.width) {
            self.scroll = 0.0;
            return;
        }
        let widths = self.natural_widths();
        let start: f32 = widths.iter().take(self.focus_index).sum();
        let end = start + widths.get(self.focus_index).copied().unwrap_or(0.0);
        if start < self.scroll {
            self.scroll = start;
        } else if end > self.scroll + rect.width {
            self.scroll = end - rect.width;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll(rect));
    }

    fn select_by_user(&mut self, index: usize, rect: LayoutRect) -> EventResponse {
        if index >= self.tabs.len() {
            return EventResponse::Ignored;
        }
        self.focus_index = index;
        if index != self.selected {
            iron_controls::widget_kit::feedback::selection();
            self.selected = index;
            if let Some(cb) = &self.on_selected {
                cb(index);
            }
        }
        self.reveal(rect);
        EventResponse::Consumed
    }

    fn content_color(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        selected: bool,
    ) -> Argb {
        if self.disabled {
            disabled_content_with(s.on_surface, levels)
        } else if !selected {
            s.on_surface_variant
        } else if self.variant == TabsVariant::Primary {
            s.primary
        } else {
            s.on_surface
        }
    }
}

impl Widget for Md3Tabs {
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
        self.sync_public();
        !self.items.as_ref().is_some_and(Bind::has_pending) && self.retained.is_clean()
    }

    fn set_wakeup_notifier(&mut self, wakeup: HostWake) {
        Bind::wake(self.items.as_ref(), &wakeup);
    }

    /// On compact tabs (36 dp) the 48 dp target of the X extends beyond the row;
    /// the outer strip is added as an extra touch box of the tabs themselves.
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<iron_engine_core::core::interaction::WidgetHitBox>,
        _boxes: &mut LayoutBoxes,
    ) {
        if self.disabled {
            return;
        }
        let row = LayoutRect::new(rect.x, f32::MIN / 4.0, rect.width, f32::MAX / 2.0);
        for (tab, r) in self.tabs.iter().zip(self.tab_rects(rect)) {
            let slot = self.slot_rect(r);
            if !tab.closable || (slot.y >= rect.y && slot.height <= rect.height) {
                continue;
            }
            let target = slot.intersect(row);
            if target.is_empty() {
                continue;
            }
            hits.push(iron_engine_core::core::interaction::WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: target,
                clip,
                z_layer: 1,
                is_focusable: false,
            });
        }
    }

    fn tick_idle(&self) -> bool {
        self.sync_public();
        !self.retained.flags().needs_tick()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.indicator.set_motion(&ctx.motion);
        self.sync_public();
        if let Some(items) = self.items.as_ref().and_then(Bind::take) {
            self.set_tabs(items);
        }
        if !std::ptr::eq(self.strings, ctx.strings()) {
            self.strings = ctx.strings();
            self.retained.mark(Dirty::ALL);
        }
        self.metrics = ctx.ui_metrics;
        if self.fade.sync(StyleSlot::Tab, &self.style, ctx) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.rtl = ctx.is_rtl();
        self.touch = ctx.size_class() == iron_engine_core::css::WindowSizeClass::Compact;
        // The row's height (in the style) and the metrics (in
        // `ctx`) are all the layout reads, and `recall` compares both.
        let height = self.row_height();
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        if let Some(reduced) = engine.reduced_motion {
            self.indicator.set_reduced_motion(reduced);
            self.fade.set_reduced_motion(reduced);
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        if let Some(rect) = boxes.get(&self.id).copied() {
            let before = self.scroll;
            if self.reveal_pending {
                self.reveal(rect);
            } else {
                self.scroll = self.scroll.clamp(0.0, self.max_scroll(rect));
            }
            if self.scroll != before {
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            }
        }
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
        let inner = clip.intersect(rect);
        out.push(shape(rect, clip, [0.0; 4], s.surface, none, 0.0));
        for (i, r) in self.tab_rects(rect).into_iter().enumerate() {
            let content = self.content_color(s, &theme.state_layers(), i == self.selected);
            let (look, mix) = self.tab_look(theme, i, r.height, content);
            // A tab has no container of its own: one is painted only when a
            // style gives it a fill or a border.
            let (border, border_width) = look.border.unwrap_or((none, 0.0));
            if look.fill.a() > 0 || border_width > 0.0 {
                let mut p = shape(r, inner, look.radii, look.fill, border, border_width);
                if look.elevation != md3_design::tokens::Elevation::Level0 {
                    p = p.with_elevation(look.elevation);
                }
                out.push(p);
            }
            let opacity = mix.layer_opacity(
                self.tab_flags(i)
                    .opacity_with(self.disabled, &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(r, inner, look.radii, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(look.content), opacity);
                out.push(p);
            }
            // Background of the X under the pointer and the changes dot, as in docking.
            let slot = self.slot_rect(r);
            let tab_clip = inner.intersect(r);
            if self.shows_close(i) && self.hovered_close == Some(i) {
                let size = self.metrics.components().dock.tab_close_size;
                let close = centered(slot, size, size);
                out.push(shape(
                    close,
                    tab_clip,
                    [size * 0.5; 4],
                    iron_controls::widget_kit::tab_chrome::close_hover_fill(s),
                    none,
                    0.0,
                ));
            }
            if self.shows_dot(i) {
                let d = self.metrics.components().tab_chrome.dirty_dot;
                out.push(shape(
                    centered(slot, d, d),
                    tab_clip,
                    [d * 0.5; 4],
                    iron_controls::widget_kit::tab_chrome::dirty_color(s),
                    none,
                    0.0,
                ));
            }
        }
        let divider = LayoutRect::new(rect.x, rect.y + rect.height - 1.0, rect.width, 1.0);
        out.push(shape(divider, clip, [0.0; 4], s.outline_variant, none, 0.0));
        if let Some(indicator) = self.indicator_rect(rect) {
            let color = if self.disabled {
                disabled_content_with(s.on_surface, &theme.state_layers())
            } else {
                s.primary
            };
            let small = self.metrics.components().tab_chrome.indicator_radius;
            let radii = match self.variant {
                _ if self.compact() => [small, small, 0.0, 0.0],
                TabsVariant::Primary => [
                    self.sizes().primary_indicator,
                    self.sizes().primary_indicator,
                    0.0,
                    0.0,
                ],
                TabsVariant::Secondary => [0.0; 4],
            };
            out.push(shape(indicator, inner, radii, color, none, 0.0));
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
        // M3 tabs: label = title-small (label-medium nas compactas).
        let style = self.label_style();
        let stacked = self.stacked_icons();
        let inner = clip.intersect(rect);
        for (i, (tab, full)) in self.tabs.iter().zip(self.tab_rects(rect)).enumerate() {
            let color = self
                .tab_look(
                    theme,
                    i,
                    full.height,
                    self.content_color(s, &theme.state_layers(), i == self.selected),
                )
                .0
                .content;
            let tab_clip = inner.intersect(full);
            // X of the closable tab, in place of the end of the tab.
            if self.shows_close(i) {
                let size = self.metrics.components().dock.tab_close_size;
                out.push(iron_controls::widget_kit::tab_chrome::close_icon(
                    centered(self.slot_rect(full), size, size),
                    self.hovered_close == Some(i),
                    s,
                    tab_clip.to_array(),
                ));
            }
            let r = self.content_rect(tab, full);
            let label = iron_engine_core::text::layout::ellipsize_weighted(
                &tab.label,
                style.size,
                style.weight,
                (r.width - self.padding() * 2.0).max(1.0),
            );
            let label_w = styled_text_width(&label, &style);
            if stacked {
                let line = style.line_height;
                let top = r.y + (r.height - ICON as f32 - 2.0 - line) * 0.5;
                let (ix, iy) = (r.x + (r.width - ICON as f32) * 0.5, top);
                if let Some(cmd) = symbol_command(
                    tab.symbol,
                    self.symbol_style,
                    ix,
                    iy,
                    ICON,
                    color.to_linear_f32_rgba(),
                    tab_clip.to_array(),
                ) {
                    out.push(cmd);
                } else if let Some(icon) = tab.icon {
                    out.push(TextDrawCommand::icon(
                        icon,
                        ix,
                        iy,
                        ICON,
                        color.to_linear_f32_rgba(),
                        tab_clip.to_array(),
                    ));
                }
                let text_row = LayoutRect::new(r.x, top + ICON as f32 + 2.0, r.width, line);
                out.push(styled_label_command(
                    &label,
                    r.x + (r.width - label_w) * 0.5,
                    text_row,
                    &style,
                    color,
                    tab_clip,
                ));
            } else {
                let icon_space = if tab.icon.is_some() || tab.symbol.is_some() {
                    ICON as f32 + 8.0
                } else {
                    0.0
                };
                let start = r.x + (r.width - label_w - icon_space) * 0.5;
                let (ix, iy) = (start, r.y + (r.height - ICON as f32) * 0.5);
                if let Some(cmd) = symbol_command(
                    tab.symbol,
                    self.symbol_style,
                    ix,
                    iy,
                    ICON,
                    color.to_linear_f32_rgba(),
                    tab_clip.to_array(),
                ) {
                    out.push(cmd);
                } else if let Some(icon) = tab.icon {
                    out.push(TextDrawCommand::icon(
                        icon,
                        ix,
                        iy,
                        ICON,
                        color.to_linear_f32_rgba(),
                        tab_clip.to_array(),
                    ));
                }
                out.push(styled_label_command(
                    &label,
                    start + icon_space,
                    r,
                    &style,
                    color,
                    tab_clip,
                ));
            }
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Hover, press, focus, selection and scroll all change here: any
        // event may change what the row paints or start the indicator.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        let (x, y) = (event.client_x, event.client_y);
        // The 48 dp target of the X can extend past the compact row.
        let hit = self
            .index_at(rect, x, y)
            .or_else(|| self.slot_at(rect, x, y));
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.focus_index = self.selected;
                self.pressed = None;
                self.hovered = None;
                self.pressed_close = None;
                self.hovered_close = None;
                return EventResponse::Handled;
            }
            _ if self.disabled || self.tabs.is_empty() => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                let close = self.close_at(rect, x, y);
                let previous_close = std::mem::replace(&mut self.hovered_close, close);
                if previous != hit || previous_close != close {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                let had_close = self.hovered_close.take().is_some();
                if self.hovered.take().is_some() || had_close {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if self.close_at(rect, x, y).is_some() => {
                self.pressed_close = self.close_at(rect, x, y);
                EventResponse::Consumed
            }
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                self.pressed = hit;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. }
                if self.pressed.is_some() || self.pressed_close.is_some() =>
            {
                self.pressed = None;
                self.pressed_close = None;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                self.pressed_close = None;
                self.hovered_close = None;
                EventResponse::Handled
            }
            DomEventKind::Wheel { .. } if self.is_scrollable(rect.width) => {
                let (right, down) = event.kind.wheel_travel().unwrap_or_default();
                // Down reveals the later tabs. In RTL they are to the left:
                // a wheel toward the right reveals the earlier ones.
                let delta = if right.abs() <= f32::EPSILON {
                    down
                } else if self.rtl {
                    -right
                } else {
                    right
                };
                let next = (self.scroll + delta).clamp(0.0, self.max_scroll(rect));
                if (next - self.scroll).abs() > f32::EPSILON {
                    self.scroll = next;
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Click => match (self.close_at(rect, x, y), hit) {
                (Some(i), _) => self.close_by_user(i),
                (None, Some(i)) => self.select_by_user(i, rect),
                (None, None) => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                // The "Close" button of each closable tab.
                if let Some(i) = self.close_ids.iter().position(|id| *id == target) {
                    return if activate {
                        self.close_by_user(i)
                    } else {
                        EventResponse::Ignored
                    };
                }
                match self.tab_ids.iter().position(|id| *id == target) {
                    Some(i) => self.select_by_user(i, rect),
                    None => EventResponse::Ignored,
                }
            }
            // Delete or Ctrl+W close the focused tab (if closable).
            DomEventKind::KeyDown {
                key_code: KEY_DELETE,
                ..
            }
            | DomEventKind::KeyDown {
                key_code: KEY_W,
                ctrl: true,
                ..
            } => self.close_by_user(self.focus_index),
            _ if is_activation_key(event) => self.select_by_user(self.focus_index, rect),
            _ => {
                // Horizontal roving focus; automatic activation
                // selects, manual activation only moves the focus.
                let mut roving =
                    RovingFocus::horizontal(self.tabs.len()).with_index(self.focus_index);
                let rtl = self.rtl;
                match key_code(event)
                    .and_then(KeyCode::from_vk)
                    .map(|key| mirror_horizontal(key, rtl))
                    .and_then(|key| roving.handle_key(key, |_| false))
                {
                    Some(next) if self.manual => {
                        self.focus_index = next;
                        self.reveal(rect);
                        EventResponse::Consumed
                    }
                    Some(next) => self.select_by_user(next, rect),
                    None => EventResponse::Ignored,
                }
            }
        }
    }

    fn is_focusable(&self) -> bool {
        !self.disabled && !self.tabs.is_empty()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focused tab's square state layer is the painted focus shape.
        match self.tab_rects(rect).get(self.focus_index) {
            Some(&r) => iron_engine_core::core::widget::FocusRing::role(
                theme,
                r,
                md3_design::tokens::CornerRole::None,
                md3_design::shape::CornerSides::All,
            ),
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.indicator.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT);
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.indicator.set_target(self.selected as f32);
        let hot = if self.fade.is_styled() {
            self.hot_tab()
        } else {
            None
        };
        let fading = self.fade.tick(|| hot, dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.indicator.tick(dt) | fading
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::TabList, rect)
            .with_orientation(AccessibleOrientation::Horizontal)
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        node.active_descendant = self.tab_ids.get(self.focus_index).copied();
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes = Vec::new();
        for (i, (tab, r)) in self.tabs.iter().zip(self.tab_rects(rect)).enumerate() {
            let Some(tab_id) = self.tab_ids.get(i).copied() else {
                continue;
            };
            let mut node = AccessibleNode::new(tab_id, AccessibilityRole::Tab, r)
                .within(rect)
                .with_position(i + 1, self.tabs.len())
                .with_label(tab.label.clone())
                .with_description(tab.dirty.then(|| self.strings.tab_modified.to_owned()))
                .with_focusable(!self.disabled)
                .with_disabled(self.disabled);
            node.selected = Some(i == self.selected);
            if let Some(panel) = self.controls.get(i) {
                node.controls = vec![*panel];
            }
            nodes.push(node);
            // Button "Close <label>"; the activate action closes the tab (the
            // keyboard reaches it through Delete or Ctrl+W on the tab).
            if let (true, Some(close_id)) = (tab.closable, self.close_ids.get(i).copied()) {
                nodes.push(
                    // The target is the whole slot, taller than a compact row.
                    AccessibleNode::new(close_id, AccessibilityRole::Button, self.slot_rect(r))
                        .within(rect)
                        .with_label(iron_engine_core::locale::fill(
                            self.strings.tab_close_template,
                            &[tab.label.as_str()],
                        ))
                        .with_disabled(self.disabled),
                );
            }
        }
        nodes
    }
}

/// Horizontal travel (dp) of a panel entering after a tab change.
pub const TAB_PANEL_SLIDE_DP: f32 = 16.0;

/// The panel of one tab (role `TabPanel`, named by its tab). Built by
/// [`Md3TabView`]; it fades and slides in by an Expressive effects spring when
/// its tab becomes active (reduced motion snaps).
pub struct Md3TabPanel {
    id: WidgetId,
    label: String,
    children: Vec<Box<dyn Widget>>,
    child_nodes: Vec<NodeId>,
    retained: RetainedContainer,
    enter: ExpressiveSpring,
    direction: f32,
}

impl std::fmt::Debug for Md3TabPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TabPanel")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("enter", &self.enter.value())
            .finish_non_exhaustive()
    }
}

impl Md3TabPanel {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(label: String, content: Option<Box<dyn Widget>>) -> Self {
        Self {
            id: WidgetId::next(),
            label,
            children: content.into_iter().collect(),
            child_nodes: Vec::new(),
            retained: RetainedContainer::new(),
            enter: ExpressiveSpring::new(1.0, SpringPreset::DefaultEffects, 0.001),
            direction: 0.0,
        }
    }

    /// The panel's content, if one was given.
    pub fn content(&self) -> Option<&dyn Widget> {
        self.children.first().map(|c| c.as_ref())
    }

    /// Entrance progress: 0 just switched, 1 settled.
    pub fn enter_progress(&self) -> f32 {
        self.enter.value().clamp(0.0, 1.0)
    }

    /// Starts the entrance; `direction` is +1 (came from the left tab) or -1.
    fn start_enter(&mut self, direction: f32) {
        self.direction = direction;
        self.enter.snap_to(0.0);
        self.enter.set_target(1.0);
        self.retained.mark(Dirty::PAINT);
    }
}

impl Widget for Md3TabPanel {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.enter.set_motion(&ctx.motion);
        if let Some(reduced) = engine.reduced_motion {
            self.enter.set_reduced_motion(reduced);
        }
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_flex_grow(1.0);
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        for child in &mut self.children {
            self.child_nodes.push(child.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paint_opacity(&self) -> f32 {
        self.enter_progress()
    }

    fn paint_transform(&self, _rect: LayoutRect) -> Affine2 {
        let p = self.enter_progress();
        if p >= 1.0 || self.direction == 0.0 {
            Affine2::IDENTITY
        } else {
            Affine2::translation((1.0 - p) * TAB_PANEL_SLIDE_DP * self.direction, 0.0)
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.enter.set_reduced_motion(reduced);
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.enter.tick(dt);
        if active {
            self.retained.mark(Dirty::PAINT);
        }
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        active
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::TabPanel, rect)
                .with_label(self.label.clone()),
        )
    }
}

/// An [`Md3Tabs`] row with one panel per tab (`Md3Tabs::with_panels`).
///
/// Only the active panel is a child: the others are parked, so they take no
/// layout and are absent from the accessibility tree and from the focus
/// order. Each `Tab` node `controls` its panel; Tab from the tab list moves
/// into the active panel. Activation is automatic or manual, as configured on
/// the `Md3Tabs` ([`Md3Tabs::with_manual_activation`]).
pub struct Md3TabView {
    id: WidgetId,
    /// `[tabs, active panel]` (just `[tabs]` without tabs).
    children: Vec<Box<dyn Widget>>,
    parked: Vec<Option<Box<dyn Widget>>>,
    panel_ids: Vec<WidgetId>,
    active: usize,
    child_nodes: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3TabView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TabView")
            .field("id", &self.id)
            .field("active", &self.active)
            .field("panel_ids", &self.panel_ids)
            .finish_non_exhaustive()
    }
}

impl Md3TabView {
    /// One panel per tab, in order. Missing panels are empty; extra panels
    /// are dropped.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(tabs: Md3Tabs, panels: Vec<Box<dyn Widget>>) -> Self {
        let mut panels = panels.into_iter();
        let mut parked: Vec<Option<Box<dyn Widget>>> =
            tabs.tabs()
                .iter()
                .map(|tab| {
                    Some(Box::new(Md3TabPanel::new(tab.label.clone(), panels.next()))
                        as Box<dyn Widget>)
                })
                .collect();
        let panel_ids: Vec<WidgetId> = parked.iter().flatten().map(|p| p.id()).collect();
        let active = tabs.selected();
        let tabs = tabs.with_controls(panel_ids.clone());
        let mut children: Vec<Box<dyn Widget>> = vec![Box::new(tabs)];
        if let Some(panel) = parked.get_mut(active).and_then(Option::take) {
            children.push(panel);
        }
        Self {
            id: WidgetId::next(),
            children,
            parked,
            panel_ids,
            active,
            child_nodes: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// Returns the tabs widget, if the node is an `Md3Tabs`.
    pub fn tabs(&self) -> Option<&Md3Tabs> {
        self.children.first()?.downcast_ref::<Md3Tabs>()
    }

    /// Mutable access to the tab row; a selection made here takes effect on
    /// the next `tick` or layout.
    pub fn tabs_mut(&mut self) -> Option<&mut Md3Tabs> {
        self.retained.mark(Dirty::LAYOUT);
        let tabs = self.children.first_mut()?.downcast_mut::<Md3Tabs>()?;
        // The caller may change anything; the row is laid out and painted again.
        tabs.retained.mark(Dirty::ALL);
        Some(tabs)
    }

    /// Index of the panel being shown.
    pub fn active(&self) -> usize {
        self.active
    }

    /// Panel ids by tab index (targets of the tabs' `controls`).
    pub fn panel_ids(&self) -> &[WidgetId] {
        &self.panel_ids
    }

    /// The active panel.
    pub fn active_panel(&self) -> Option<&Md3TabPanel> {
        self.children.get(1)?.downcast_ref::<Md3TabPanel>()
    }

    /// Programmatic selection (no callback); the panel switches at once.
    pub fn select(&mut self, index: usize) {
        if let Some(tabs) = self
            .children
            .first_mut()
            .and_then(|t| t.downcast_mut::<Md3Tabs>())
        {
            tabs.select(index);
        }
        self.sync();
    }

    /// Swaps the shown panel to the tab row's selection. True if it changed.
    fn sync(&mut self) -> bool {
        let Some(selected) = self.tabs().map(Md3Tabs::selected) else {
            return false;
        };
        if selected == self.active || selected >= self.parked.len() {
            return false;
        }
        if self.children.len() > 1 {
            if let Some(old) = self.children.pop() {
                if let Some(slot) = self.parked.get_mut(self.active) {
                    *slot = Some(old);
                }
            }
        }
        let direction = if selected > self.active { 1.0 } else { -1.0 };
        if let Some(mut next) = self.parked.get_mut(selected).and_then(Option::take) {
            if let Some(panel) = next.downcast_mut::<Md3TabPanel>() {
                panel.start_enter(direction);
            }
            self.children.push(next);
        }
        self.active = selected;
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        true
    }
}

impl Widget for Md3TabView {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.sync();
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_flex_grow(1.0);
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        for child in &mut self.children {
            self.child_nodes.push(child.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        self.sync();
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
        for panel in self.parked.iter_mut().flatten() {
            panel.set_reduced_motion(reduced);
        }
    }

    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        for child in &mut self.children {
            child.set_wakeup_notifier(wakeup.clone());
        }
        for panel in self.parked.iter_mut().flatten() {
            panel.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let switched = self.sync();
        let mut active = false;
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        active || switched
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        for child in &mut self.children {
            visit(child.as_mut());
        }
        for panel in self.parked.iter_mut().flatten() {
            visit(panel.as_mut());
        }
    }
}
