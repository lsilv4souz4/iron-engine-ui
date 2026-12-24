//! # Tab Groups and Panel Navigation Bar (Task 13)
//!
//! Material Design 3 styled tabs with active selection, bottom focus indicator,
//! close button `×`, modified-content indicator `•`, title measurement and drag support.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::interaction::touch_area;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::docking::PanelId;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::ComponentMetrics;

use std::collections::HashMap;

use iron_controls::menus::menu::{Md3ContextMenu, Md3MenuItem};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};

// Standard-density defaults; the tab group reads the theme value through
// `UiMetrics::components().dock`.
/// Height of the tab bar, in dp.
pub const TAB_BAR_HEIGHT_DP: f32 = ComponentMetrics::MATERIAL3.dock.tab_bar_height;
/// Minimum width of a tab, in dp.
pub const TAB_MIN_WIDTH_DP: f32 = ComponentMetrics::MATERIAL3.dock.tab_min_width;
/// Maximum width of a tab, in dp.
pub const TAB_MAX_WIDTH_DP: f32 = ComponentMetrics::MATERIAL3.dock.tab_max_width;
/// Size of the tab's close button, in dp.
pub const CLOSE_BTN_SIZE_DP: f32 = ComponentMetrics::MATERIAL3.dock.tab_close_size;
/// Smallest side a pointer target gets (WCAG 2.5.8).
const MIN_POINTER_TARGET_DP: f32 = 24.0;

/// Truncates a string, appending the ellipsis character `…` if it exceeds `max_chars`.
pub fn truncate_with_ellipsis(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", truncated)
    }
}

/// Action triggered by an interaction on the tab bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabAction {
    /// Select the panel's tab.
    Select(PanelId),
    /// Close the panel's tab.
    Close(PanelId),
    /// Starts dragging a tab.
    StartDrag {
        /// Dragged panel.
        panel: PanelId,
        /// Drag origin position.
        origin: (i32, i32),
    },
    /// Starts moving the panel with the keyboard (the "Move Panel" menu
    /// item, or Ctrl+Shift+M on the focused bar).
    MoveWithKeyboard(PanelId),
}

/// Shortcut of the keyboard move of the active tab, shown in its menu.
pub const MOVE_PANEL_SHORTCUT: &str = "Ctrl+Shift+M";
/// Key of a tab in the style fade: stable while tabs are closed, added or
/// moved, unlike its position in the bar.
fn tab_key(id: &PanelId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

/// Docking tab container.
#[derive(Debug)]
pub struct DockTabGroup {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Laid out in a touch window (size class Compact).
    touch: bool,
    id: WidgetId,
    /// Id of the tab group in the model.
    pub group_id: iron_engine_core::docking::NodeIndex,
    /// Panel ids, in display order.
    pub tabs: Vec<PanelId>,
    /// Selected tab, if any.
    pub active_tab: Option<PanelId>,
    /// Widgets of the active content.
    pub active_content: Vec<Box<dyn Widget>>,
    /// Content of each tab, indexed by panel id.
    pub tab_contents: HashMap<PanelId, Box<dyn Widget>>,
    /// Displayed title of each tab.
    pub titles: HashMap<PanelId, String>,
    /// Metadata of each panel in the group.
    pub metadata: HashMap<PanelId, crate::docking_ui::PanelMetadata>,
    hovered_tab: Option<PanelId>,
    hovered_close: Option<PanelId>,
    drag_pending: Option<(PanelId, LogicalPoint)>,
    /// Tab whose close button a finger pressed: it closes on release.
    pressed_close: Option<PanelId>,
    /// State style of the tabs set on this group.
    item_style: iron_controls::widget_kit::style::StyleOverride,
    /// Style change of the hovered, pressed or keyboard-current tab (an
    /// index into `tabs`).
    tabs_fade: iron_controls::widget_kit::state_fade::ItemFade<u64>,
    /// Tab action awaiting processing.
    pub pending_action: Option<TabAction>,
    /// Close requests from multi-tab commands ("close others", "close to the
    /// right"). The group never closes tabs itself: the owning workspace
    /// applies each request through the registry veto and the model.
    pub pending_closes: Vec<PanelId>,
    /// Horizontal offset of the tab bar.
    pub scroll_offset_x: f32,
    /// Context menu open over a tab, with the panel id.
    pub context_menu: Option<(PanelId, Md3ContextMenu)>,
    /// Point/tab where the menu was opened and the last window
    /// viewport received in the overlay; the menu is positioned against it.
    menu_anchor: LayoutRect,
    viewport: std::cell::Cell<LayoutRect>,
    /// Rectangle of the group in the last render: the menu's overlay box delivers
    /// events with the menu's bounds, and the bar needs the real geometry.
    group_rect: std::cell::Cell<LayoutRect>,
    /// The bar itself has keyboard focus.
    bar_focused: bool,
    /// Stable IDs of the virtual accessible nodes (tab, close button) per panel.
    semantic_ids: std::cell::RefCell<HashMap<PanelId, (WidgetId, WidgetId)>>,
    /// Retained layout; the active content is the only child. The
    /// public fields of a mounted group are only reached through
    /// `downcast_mut` (the workspace does so), which marks everything.
    retained: RetainedContainer,
    /// The fixed texts of the bar, the menu and the close
    /// buttons, in the locale of the last layout context (pt-BR until then).
    strings: &'static UiStrings,
}

/// What the bar paints besides titles and metadata (see `DockTabGroup::paint_key`).
type PaintKey = (
    Option<PanelId>,
    Option<PanelId>,
    Option<PanelId>,
    bool,
    u32,
    usize,
    bool,
);

impl DockTabGroup {
    /// Creates a tab group with the given panels.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(group_id: iron_engine_core::docking::NodeIndex, tabs: Vec<PanelId>) -> Self {
        let active = tabs.first().cloned();
        Self {
            metrics: Default::default(),
            touch: false,
            id: WidgetId::next(),
            group_id,
            tabs,
            active_tab: active,
            active_content: Vec::new(),
            tab_contents: HashMap::new(),
            titles: HashMap::new(),
            metadata: HashMap::new(),
            hovered_tab: None,
            hovered_close: None,
            drag_pending: None,
            pressed_close: None,
            item_style: iron_controls::widget_kit::style::StyleOverride::NONE,
            tabs_fade: iron_controls::widget_kit::state_fade::ItemFade::default(),
            pending_action: None,
            pending_closes: Vec::new(),
            scroll_offset_x: 0.0,
            context_menu: None,
            menu_anchor: LayoutRect::default(),
            viewport: std::cell::Cell::new(LayoutRect::default()),
            group_rect: std::cell::Cell::new(LayoutRect::default()),
            bar_focused: false,
            semantic_ids: Default::default(),
            retained: RetainedContainer::new(),
            strings: UiStrings::of(Locale::default()),
        }
    }

    /// Per-instance style of the tabs.
    pub fn item_style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        &self.item_style
    }

    /// Per-instance style of the tabs: what `style` sets at rest (fill,
    /// border, corners, elevation) replaces the `DockTab` slot's value (the
    /// active tab keeps its fill), and its state patches (hovered, pressed,
    /// focused, selected) go over the theme's, for this group only.
    #[must_use]
    pub fn with_item_style(
        mut self,
        style: iron_controls::widget_kit::style::StyleOverride,
    ) -> Self {
        self.item_style = style;
        self
    }

    /// Changes the per-instance style of the tabs and repaints, only if it
    /// changed.
    pub fn set_item_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if self.item_style != style {
            self.item_style = style;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// The interaction state the style of the tab `id` follows: selected
    /// when active, pressed from the press on it until the drag starts.
    fn tab_state(&self, id: &PanelId) -> md3_design::app_style::InteractionState {
        let active = self.active_tab.as_ref() == Some(id);
        md3_design::app_style::InteractionState::REST
            .selected(active)
            .hovered(self.hovered_tab.as_ref() == Some(id))
            .pressed(self.drag_pending.as_ref().is_some_and(|(tab, _)| tab == id))
            .focused(
                active && self.bar_focused && iron_engine_core::core::interaction::focus_visible(),
            )
    }

    /// The tab the style change follows: the pressed one, else the hovered
    /// one, else the active one while the bar shows the keyboard focus.
    fn hot_tab(&self) -> Option<(u64, md3_design::app_style::InteractionState)> {
        let id = self
            .drag_pending
            .as_ref()
            .map(|(tab, _)| tab)
            .or(self.hovered_tab.as_ref())
            .or_else(|| {
                (self.bar_focused && iron_engine_core::core::interaction::focus_visible())
                    .then_some(self.active_tab.as_ref())
                    .flatten()
            })?;
        self.tabs
            .contains(id)
            .then(|| (tab_key(id), self.tab_state(id)))
    }

    /// The state style of the tab `id`, `height` dp tall.
    fn tab_mix(
        &self,
        theme: &ThemeManager,
        id: &PanelId,
        height: f32,
    ) -> iron_controls::widget_kit::state_fade::StateMix {
        self.tabs_fade.mix(
            theme,
            md3_design::app_style::StyleSlot::DockTab,
            &self.item_style,
            height,
            tab_key(id),
            || self.tab_state(id),
        )
    }

    /// What an event can change in the bar's paint.
    fn paint_key(&self) -> PaintKey {
        (
            self.active_tab.clone(),
            self.hovered_tab.clone(),
            self.hovered_close.clone(),
            self.bar_focused,
            self.scroll_offset_x.to_bits(),
            self.tabs.len(),
            self.context_menu.is_some(),
        )
    }

    with_id_builder!();

    /// Stable IDs (tab, close) of the panel in the accessibility tree.
    pub fn tab_semantic_ids(&self, panel: &PanelId) -> (WidgetId, WidgetId) {
        *self
            .semantic_ids
            .borrow_mut()
            .entry(panel.clone())
            .or_insert_with(|| (WidgetId::next(), WidgetId::next()))
    }

    /// The tab bar has keyboard focus (arrows, Delete, Shift+F10).
    pub fn is_bar_focused(&self) -> bool {
        self.bar_focused
    }

    /// The bar's name with its first tab, so two groups of one dock
    /// ("Tabs: Code", "Tabs: Notes") are told apart.
    fn bar_label(&self) -> String {
        match self.tabs.first() {
            Some(first) => format!("{}: {}", self.strings.tab_bar_label, self.tab_title(first)),
            None => self.strings.tab_bar_label.to_owned(),
        }
    }

    fn tab_title(&self, id: &PanelId) -> String {
        self.titles
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.as_str().to_string())
    }

    /// Opens the tab's context menu anchored at `anchor`, contained in the viewport.
    fn open_context_menu(&mut self, panel: PanelId, anchor: LayoutRect) {
        let menu_items = vec![
            Md3MenuItem::new("close", self.strings.tab_menu_close).with_shortcut("Ctrl+W"),
            Md3MenuItem::new("close_others", self.strings.tab_menu_close_others),
            Md3MenuItem::new("close_right", self.strings.tab_menu_close_right),
            Md3MenuItem::new("move", self.strings.tab_menu_move).with_shortcut(MOVE_PANEL_SHORTCUT),
        ];
        let mut menu = Md3ContextMenu::new(menu_items);
        menu.set_ui_metrics(self.metrics);
        menu.show(anchor.x, anchor.y);
        self.menu_anchor = anchor;
        if let Some(viewport) = self.menu_viewport() {
            menu.place_in(anchor, viewport);
        }
        self.context_menu = Some((panel, menu));
    }

    /// Window viewport seen in the last overlay. Before the first overlay the
    /// menu stays at the requested point and is repositioned on the next frame.
    fn menu_viewport(&self) -> Option<LayoutRect> {
        let viewport = self.viewport.get();
        (viewport.width > 0.0 && viewport.height > 0.0).then_some(viewport)
    }

    fn active_index(&self) -> Option<usize> {
        self.active_tab
            .as_ref()
            .and_then(|active| self.tabs.iter().position(|id| id == active))
    }

    /// Updates the displayed title of a tab.
    pub fn set_title(&mut self, id: PanelId, title: impl Into<String>) {
        self.titles.insert(id, title.into());
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// Updates the metadata of a panel.
    pub fn set_metadata(&mut self, id: PanelId, meta: crate::docking_ui::PanelMetadata) {
        self.titles.insert(id.clone(), meta.title.clone());
        self.metadata.insert(id, meta);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// Adds the content of a tab.
    pub fn add_tab_content(&mut self, id: PanelId, content: Box<dyn Widget>) {
        self.retained.mark(Dirty::ALL);
        if self.active_tab.as_ref() == Some(&id) {
            self.active_content = vec![content];
        } else {
            self.tab_contents.insert(id, content);
        }
    }

    /// Selects the tab of the given panel.
    pub fn select_tab(&mut self, id: PanelId) {
        if self.active_tab.as_ref() == Some(&id) {
            return;
        }
        // The active content (the only child) changes.
        self.retained.mark(Dirty::ALL);
        if let Some(prev_active) = self.active_tab.take() {
            if let Some(prev_content) = self.active_content.pop() {
                self.tab_contents.insert(prev_active, prev_content);
            }
        }
        self.active_tab = Some(id.clone());
        if let Some(new_content) = self.tab_contents.remove(&id) {
            self.active_content = vec![new_content];
        }
    }

    /// Sets the initial active tab.
    pub fn with_active(mut self, active: PanelId) -> Self {
        self.active_tab = Some(active);
        self
    }

    /// Collects all active and inactive tab contents to preserve widget state.
    pub fn harvest_contents(&mut self) -> Vec<(PanelId, String, Box<dyn Widget>)> {
        self.retained.mark(Dirty::ALL);
        let mut out = Vec::new();
        if let Some(active_id) = self.active_tab.take() {
            if let Some(content) = self.active_content.pop() {
                let title = self
                    .titles
                    .remove(&active_id)
                    .unwrap_or_else(|| active_id.as_str().to_string());
                out.push((active_id, title, content));
            }
        }
        for (id, content) in self.tab_contents.drain() {
            let title = self
                .titles
                .remove(&id)
                .unwrap_or_else(|| id.as_str().to_string());
            out.push((id, title, content));
        }
        out
    }

    /// Height of the tab bar. In a touch window (size class Compact)
    /// at least a touch target, so each tab and its close button get 48 dp.
    pub fn tab_bar_height(&self) -> f32 {
        let floor = if self.touch {
            self.metrics.components().touch_target
        } else {
            0.0
        };
        self.metrics
            .row_height(self.metrics.components().dock.tab_bar_height, 20.0, 8.0)
            .max(floor)
    }
    fn tab_width(&self) -> f32 {
        120.0 * self.metrics.text_scale().max(1.0)
    }
    /// Rectangle of the tab bar inside `total_rect`.
    pub fn tab_bar_rect(&self, total_rect: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            total_rect.x,
            total_rect.y,
            total_rect.width,
            self.tab_bar_height(),
        )
    }

    /// Rectangle of the content below the tab bar.
    pub fn content_rect(&self, total_rect: LayoutRect) -> LayoutRect {
        let y = total_rect.y + self.tab_bar_height();
        let h = (total_rect.height - self.tab_bar_height()).max(0.0);
        LayoutRect::new(total_rect.x, y, total_rect.width, h)
    }

    /// Rectangle of the tab at index `index` in the bar.
    pub fn compute_tab_rect(&self, index: usize, bar_rect: LayoutRect) -> LayoutRect {
        let tab_w = self.tab_width();
        let x = bar_rect.x + (index as f32 * (tab_w + 2.0)) - self.scroll_offset_x;
        LayoutRect::new(x, bar_rect.y, tab_w, bar_rect.height)
    }

    /// Rectangle of the close button inside the tab.
    pub fn compute_close_rect(&self, tab_rect: LayoutRect) -> LayoutRect {
        let size = self.metrics.components().dock.tab_close_size;
        LayoutRect::new(
            tab_rect.x + tab_rect.width - size - 6.0,
            tab_rect.y + (tab_rect.height - size) / 2.0,
            size,
            size,
        )
    }

    /// What a press on the close button takes: a square around the
    /// glyph of at least 24 dp (the pointer minimum), the bar height in a
    /// touch window, never wider than the room left of the tab's end. The
    /// glyph keeps its size ([`compute_close_rect`](Self::compute_close_rect)).
    pub fn compute_close_target(&self, tab_rect: LayoutRect) -> LayoutRect {
        let glyph = self.compute_close_rect(tab_rect);
        let side = if self.touch {
            tab_rect.height
        } else {
            glyph.width.max(MIN_POINTER_TARGET_DP)
        }
        .min(tab_rect.height)
        .min(tab_rect.width * 0.5);
        let cx = glyph.x + glyph.width * 0.5;
        let right = tab_rect.x + tab_rect.width;
        let x = (cx - side * 0.5).min(right - side);
        LayoutRect::new(x, tab_rect.y + (tab_rect.height - side) * 0.5, side, side)
    }

    /// What a finger's press on the close button takes: a touch target wide
    /// from the tab's end, at most half the tab, and the touch height of the
    /// bar.
    fn close_touch_target(&self, tab_rect: LayoutRect) -> LayoutRect {
        let side = self
            .metrics
            .components()
            .touch_target
            .min(tab_rect.width * 0.5);
        let row = touch_area(tab_rect);
        LayoutRect::new(tab_rect.x + tab_rect.width - side, row.y, side, row.height)
    }

    /// The group's rectangle for an event delivered with `rect`. The boxes of
    /// the menu and of the tabs deliver their own rectangle; the bar needs
    /// the group's, seen in the last render.
    fn event_group_rect(&self, rect: LayoutRect) -> LayoutRect {
        let group = self.group_rect.get();
        if !group.is_empty() && (self.context_menu.is_some() || self.is_tab_box(rect)) {
            group
        } else {
            rect
        }
    }

    /// Whether `rect` is the hit box of one of the tabs.
    fn is_tab_box(&self, rect: LayoutRect) -> bool {
        let bar = self.tab_bar_rect(self.group_rect.get());
        self.tab_boxes(bar).any(|tab| tab == rect)
    }

    /// The part of each tab inside the bar, without the tabs scrolled out.
    fn tab_boxes(&self, bar: LayoutRect) -> impl Iterator<Item = LayoutRect> + '_ {
        (0..self.tabs.len())
            .map(move |i| self.compute_tab_rect(i, bar).intersect(bar))
            .filter(|tab| !tab.is_empty())
    }

    /// Cycles to the next tab in the group (Ctrl+Tab).
    pub fn cycle_next_tab(&mut self) -> Option<PanelId> {
        if self.tabs.is_empty() {
            return None;
        }
        let current_idx = self
            .active_tab
            .as_ref()
            .and_then(|cur| self.tabs.iter().position(|id| id == cur))
            .unwrap_or(0);
        let next_idx = (current_idx + 1) % self.tabs.len();
        let next_id = self.tabs.get(next_idx)?.clone();
        self.select_tab(next_id.clone());
        Some(next_id)
    }

    /// Cycles to the previous tab in the group (Ctrl+Shift+Tab).
    pub fn cycle_prev_tab(&mut self) -> Option<PanelId> {
        if self.tabs.is_empty() {
            return None;
        }
        let current_idx = self
            .active_tab
            .as_ref()
            .and_then(|cur| self.tabs.iter().position(|id| id == cur))
            .unwrap_or(0);
        let prev_idx = if current_idx == 0 {
            self.tabs.len() - 1
        } else {
            current_idx - 1
        };
        let prev_id = self.tabs.get(prev_idx)?.clone();
        self.select_tab(prev_id.clone());
        Some(prev_id)
    }

    fn is_closable(&self, id: &PanelId) -> bool {
        self.metadata.get(id).map(|m| m.closable).unwrap_or(true)
    }

    /// Removes the active tab from this standalone group immediately.
    ///
    /// Inside a `DockWorkspaceView` user gestures never call this: they post
    /// `TabAction::Close` requests so the workspace can apply the registry veto
    /// and keep the model as the source of truth.
    pub fn close_active_tab(&mut self) -> Option<PanelId> {
        let active = self.active_tab.clone()?;
        self.close_tab(&active);
        Some(active)
    }

    /// Removes a tab and drops its content. Bypasses the registry veto; see
    /// [`Self::close_active_tab`].
    pub fn close_tab(&mut self, id: &PanelId) {
        if let Some(pos) = self.tabs.iter().position(|t| t == id) {
            self.retained.mark(Dirty::ALL);
            self.tabs.remove(pos);
            self.tab_contents.remove(id);
            if self.active_tab.as_ref() == Some(id) {
                self.active_tab = None;
                self.active_content.clear();
                if !self.tabs.is_empty() {
                    let next_idx = pos.min(self.tabs.len() - 1);
                    if let Some(next_id) = self.tabs.get(next_idx).cloned() {
                        self.select_tab(next_id);
                    }
                }
            }
        }
    }
}

impl Widget for DockTabGroup {
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let bar_rect = self.tab_bar_rect(rect);
        let focus = self
            .active_index()
            .map_or(bar_rect, |i| self.compute_tab_rect(i, bar_rect));
        iron_engine_core::core::widget::FocusRing::slot(
            theme,
            focus,
            md3_design::app_style::StyleSlot::DockTab,
        )
    }

    fn has_open_popup(&self) -> bool {
        self.context_menu
            .as_ref()
            .is_some_and(|(_, menu)| menu.is_open())
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_container!(retained, active_content);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        // A touch window raises the bar to a touch target.
        let touch = ctx.size_class() == iron_engine_core::css::WindowSizeClass::Compact;
        if touch != self.touch {
            self.touch = touch;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
        // Read before the retained path below, so a clean node still takes the locale.
        self.strings = ctx.strings();
        if let Some((_, menu)) = &mut self.context_menu {
            menu.set_ui_metrics(ctx.ui_metrics);
        }
        if self.tabs_fade.sync(
            md3_design::app_style::StyleSlot::DockTab,
            &self.item_style,
            ctx,
        ) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // The node is a plain layout style (not a flex style): the bar height
        // it pads with goes in the key; the metrics are in the context.
        let flex = iron_engine_core::css::flexbox::FlexDivStyle::col();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            RetainedContainer::children_key(&self.active_content).hash(&mut hasher);
            self.tab_bar_height().to_bits().hash(&mut hasher);
            hasher.finish()
        };
        if self.retained.clean(&self.active_content) {
            if let Some(node) = self.retained.recall(engine, ctx, &flex, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let content_node = if let Some(content) = self.active_content.first_mut() {
            content.laid_out(engine, ctx)
        } else {
            engine.fallback_leaf_node()
        };

        // Make sure the content stays below the tab bar (36dp)
        let style = iron_engine_core::layout::LayoutStyle {
            display: iron_engine_core::layout::Display::Flex,
            // The engine needs every container to be
            // the containing block of its absolute children.
            position_type: iron_engine_core::layout::PositionType::Relative,
            flex_direction: iron_engine_core::layout::FlexDirection::Column,
            size: iron_engine_core::layout::Size {
                width: iron_engine_core::layout::Length::Percent(100.0),
                height: iron_engine_core::layout::Length::Percent(100.0),
            },
            padding: iron_engine_core::layout::Edges::new()
                .with(
                    iron_engine_core::layout::Edge::Top,
                    iron_engine_core::layout::Length::Points(self.tab_bar_height()),
                )
                .with(
                    iron_engine_core::layout::Edge::Right,
                    iron_engine_core::layout::Length::Points(0.0),
                )
                .with(
                    iron_engine_core::layout::Edge::Bottom,
                    iron_engine_core::layout::Length::Points(0.0),
                )
                .with(
                    iron_engine_core::layout::Edge::Left,
                    iron_engine_core::layout::Length::Points(0.0),
                ),
            ..Default::default()
        };
        let node = engine.new_container_node(style, &[content_node]);
        self.retained.record(engine, start, node, ctx, &flex, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.group_rect.set(rect);
        let bar_rect = self.tab_bar_rect(rect);
        let eff_clip = clip.intersect(rect);
        let s = theme.scheme();
        let clip_arr = eff_clip.to_array();

        // 1. Tab bar background (MD3 Surface Container)
        use iron_controls::widget_kit::style::{paint_surface, resolve, StyleOverride};
        use md3_design::app_style::{FillRole, StyleSlot};
        let bar_look = resolve(
            theme,
            StyleSlot::DockTabBar,
            &StyleOverride::NONE,
            bar_rect.height,
        );
        instances.push(paint_surface(theme, &bar_look, bar_rect, eff_clip, 1.0));

        // 2. Render each tab
        for (i, tab_id) in self.tabs.iter().enumerate() {
            let tab_r = self.compute_tab_rect(i, bar_rect);
            let is_active = self.active_tab.as_ref() == Some(tab_id);
            let is_hovered = self.hovered_tab.as_ref() == Some(tab_id);

            // The active tab takes the slot fill; the others sit on the bar
            // (or one step above it under the pointer).
            let local = if is_active {
                StyleOverride::NONE
            } else if is_hovered {
                StyleOverride {
                    fill: Some(FillRole::ContainerHigh),
                    ..StyleOverride::NONE
                }
            } else {
                StyleOverride {
                    fill: Some(FillRole::Container),
                    ..StyleOverride::NONE
                }
            };
            // What the instance sets at rest for the tabs goes over the
            // role; the fill of the active tab stays, so it still reads.
            let own = &self.item_style;
            let local = StyleOverride {
                corner: own.corner,
                radii: own.radii,
                fill: if is_active {
                    local.fill
                } else {
                    own.fill.or(local.fill)
                },
                border: own.border,
                material: own.material,
                elevation: own.elevation,
                states: local.states,
                ripple: own.ripple,
            };
            let mut tab_look = resolve(theme, StyleSlot::DockTab, &local, tab_r.height);
            let mix = self.tab_mix(theme, tab_id, tab_r.height);
            mix.apply(&mut tab_look);
            let mut tab = paint_surface(theme, &tab_look, tab_r, eff_clip, 1.0);
            if !mix.is_empty() {
                let mut layer = mix.layer_color(s.on_surface).to_linear_f32_rgba();
                layer[3] *= mix.layer_opacity(0.0).clamp(0.0, 1.0);
                tab.state_color = layer;
            }
            instances.push(tab);

            // Material 3 indicator on the bottom edge of the active tab
            if is_active {
                let indicator_h = self.metrics.components().tab_chrome.indicator;
                let radius = self.metrics.components().tab_chrome.indicator_radius;
                let ind_y = tab_r.y + tab_r.height - indicator_h;
                instances.push(GpuPrimitiveInstance {
                    bounds: [tab_r.x + 8.0, ind_y, tab_r.width - 16.0, indicator_h],
                    clip_bounds: clip_arr,
                    corner_radii: [radius, radius, 0.0, 0.0],
                    bg_color: s.primary.to_linear_f32_rgba(),
                    state_color: [0.0; 4],
                    border_color: [0.0; 4],
                    ripple_data: [0.0; 4],
                    shadow_data: [0.0; 4],
                    shadow_key: [0.0; 4],
                    notch_data: [0.0; 4],
                });
            }

            // Background of the Close button '×' if hovered and closable
            let meta = self.metadata.get(tab_id);
            let is_closable = meta.map(|m| m.closable).unwrap_or(true);
            let close_r = self.compute_close_rect(tab_r);
            if is_closable && self.hovered_close.as_ref() == Some(tab_id) {
                instances.push(GpuPrimitiveInstance {
                    bounds: [close_r.x, close_r.y, close_r.width, close_r.height],
                    clip_bounds: clip_arr,
                    corner_radii: [close_r.width / 2.0; 4],
                    bg_color: iron_controls::widget_kit::tab_chrome::close_hover_fill(s)
                        .to_linear_f32_rgba(),
                    state_color: [0.0; 4],
                    border_color: [0.0; 4],
                    ripple_data: [0.0; 4],
                    shadow_data: [0.0; 4],
                    shadow_key: [0.0; 4],
                    notch_data: [0.0; 4],
                });
            }
        }
    }

    /// With the menu open the overlay receives the window viewport,
    /// and the menu is no longer clipped by the group itself.
    fn overlay_uses_window_viewport(&self) -> bool {
        self.context_menu.is_some()
    }

    fn render_overlay(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // Render the context menu on the overlay layer (after the active content)
        if let Some((_, menu)) = &self.context_menu {
            self.viewport.set(clip);
            let mut menu = menu.clone();
            menu.place_in(self.menu_anchor, clip);
            menu.render(menu.bounds(), clip, theme, instances);
        }
    }

    fn render_overlay_text(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        // Render the context menu text on the overlay layer (after the active content)
        if let Some((_, menu)) = &self.context_menu {
            let mut menu = menu.clone();
            menu.place_in(self.menu_anchor, clip);
            menu.render_text(menu.bounds(), clip, theme, text_commands);
        }
    }

    /// Pointer box of the open menu outside the group's bounds, or one box per
    /// tab, so a finger beside the bar reaches the nearest tab.
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<iron_engine_core::core::interaction::WidgetHitBox>,
        _boxes: &mut LayoutBoxes,
    ) {
        if let Some((_, menu)) = &self.context_menu {
            self.viewport.set(clip);
            let mut menu = menu.clone();
            menu.place_in(self.menu_anchor, clip);
            hits.push(iron_engine_core::core::interaction::WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: menu.bounds(),
                clip,
                z_layer: 10,
                is_focusable: self.is_focusable(),
            });
            return;
        }
        for tab in self.tab_boxes(self.tab_bar_rect(rect)) {
            hits.push(iron_engine_core::core::interaction::WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: tab,
                clip,
                z_layer: 0,
                is_focusable: self.is_focusable(),
            });
        }
    }

    fn is_focusable(&self) -> bool {
        !self.tabs.is_empty()
    }

    /// The bar is a TabList; each tab is a virtual Tab node
    /// (selected, "modified" in the description) and each closable tab has a
    /// virtual "Close" button. Native actions arrive as AccessibilityItem.
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::TabList,
            self.tab_bar_rect(rect),
        )
        .with_label(self.bar_label())
        .with_focusable(self.is_focusable())
        .with_focused(self.bar_focused && self.is_focusable());
        node.active_descendant = self
            .active_tab
            .as_ref()
            .map(|id| self.tab_semantic_ids(id).0);
        Some(node)
    }

    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        let bar_rect = self.tab_bar_rect(rect);
        let mut nodes = Vec::new();
        for (i, panel) in self.tabs.iter().enumerate() {
            let (tab_id, close_id) = self.tab_semantic_ids(panel);
            let tab_r = self.compute_tab_rect(i, bar_rect);
            let title = self.tab_title(panel);
            let dirty = self.metadata.get(panel).is_some_and(|m| m.is_dirty);
            // A finger's press goes to the close button first, then the tab.
            let closable = self.is_closable(panel);
            let close_finger = self.close_touch_target(tab_r);
            let mut tab_finger = touch_area(tab_r);
            if closable {
                tab_finger.width -= close_finger.width;
            }
            nodes.push(
                AccessibleNode::new(tab_id, AccessibilityRole::Tab, tab_r)
                    .with_label(title.clone())
                    // The arrow keys of the focused bar move through the tabs.
                    .with_focusable(true)
                    .with_selected(self.active_tab.as_ref() == Some(panel))
                    .with_finger_area(tab_r, tab_finger)
                    .with_description(dirty.then(|| self.strings.tab_modified.to_string())),
            );
            if closable {
                let close_r = self.compute_close_target(tab_r);
                nodes.push(
                    AccessibleNode::new(close_id, AccessibilityRole::Button, close_r)
                        .with_finger_area(close_r, close_finger)
                        .with_label(fill(self.strings.tab_close_template, &[&title])),
                );
            }
        }
        // Panels that left the group release their ids.
        self.semantic_ids
            .borrow_mut()
            .retain(|panel, _| self.tabs.contains(panel));
        nodes
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let bar_rect = self.tab_bar_rect(rect);
        let eff_clip = clip.intersect(rect);
        let s = theme.scheme();
        let clip_arr = eff_clip.to_array();

        for (i, tab_id) in self.tabs.iter().enumerate() {
            let tab_r = self.compute_tab_rect(i, bar_rect);
            let is_active = self.active_tab.as_ref() == Some(tab_id);
            let meta = self.metadata.get(tab_id);
            let is_closable = meta.map(|m| m.closable).unwrap_or(true);
            let is_dirty = meta.map(|m| m.is_dirty).unwrap_or(false);

            let text_color = if is_active {
                s.on_surface
            } else {
                s.on_surface_variant
            };

            let text_x = tab_r.x + 12.0;
            let tab_label = self.metrics.type_style(TypeRole::LabelMedium);
            let text_y = tab_r.y + tab_r.height * 0.5 + baseline_offset(tab_label.size);

            let raw_title = self
                .titles
                .get(tab_id)
                .cloned()
                .unwrap_or_else(|| tab_id.as_str().to_string());
            let title = if is_dirty {
                format!("{} •", raw_title)
            } else {
                raw_title
            };
            let available = (tab_r.width - if is_closable { 42.0 } else { 24.0 }).max(0.0);
            let display_title = iron_engine_core::text::layout::ellipsize_weighted(
                &title,
                tab_label.size,
                tab_label.weight,
                available,
            );

            let final_color = if is_dirty && !is_active {
                iron_controls::widget_kit::tab_chrome::dirty_color(s)
            } else {
                text_color
            };
            // A resting fill of the instance style brings the color that
            // reads over it (the active tab keeps its own fill).
            let final_color = match self.item_style.fill {
                Some(fill) if !is_active => {
                    iron_controls::widget_kit::style::resolve(
                        theme,
                        md3_design::app_style::StyleSlot::DockTab,
                        &iron_controls::widget_kit::style::StyleOverride::NONE.fill(fill),
                        tab_r.height,
                    )
                    .on_fill
                }
                _ => final_color,
            };
            let final_color = self
                .tab_mix(theme, tab_id, tab_r.height)
                .content(final_color);

            text_commands.push(TextDrawCommand::styled(
                display_title,
                text_x,
                text_y,
                &tab_label,
                final_color.to_linear_f32_rgba(),
                eff_clip
                    .intersect(LayoutRect::new(text_x, tab_r.y, available, tab_r.height))
                    .to_array(),
            ));

            // Close button '×' rendered only if the panel is closable
            if is_closable {
                let close_r = self.compute_close_rect(tab_r);
                let is_close_hovered = self.hovered_close.as_ref() == Some(tab_id);
                // Vector MD3 icon instead of the '×' glyph (the
                // same X as the closable tabs of Md3Tabs).
                text_commands.push(iron_controls::widget_kit::tab_chrome::close_icon(
                    close_r,
                    is_close_hovered,
                    s,
                    clip_arr,
                ));
            }
        }
        // The context menu text goes only on the overlay (it used to be drawn
        // twice, the second clipped by the group).
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.active_content
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.active_content
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // An event that changes what the bar paints marks it, also
        // one answered `Ignored` (a hover leaving every tab). With the menu
        // open, its own state (the hovered item) is painted too.
        let before = self.paint_key();
        let menu = self.context_menu.is_some();
        let response = self.handle_bar(event, rect);
        let changed = self.paint_key() != before;
        if menu || changed {
            self.retained.mark(Dirty::PAINT);
        }
        // Presses and focus move the state the tab style follows, and the
        // style reaches the titles too.
        if self.tabs_fade.is_styled()
            && (changed || !matches!(event.kind, DomEventKind::PointerMove { .. }))
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        response
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.tabs_fade.set_reduced_motion(reduced);
        for child in &mut self.active_content {
            child.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in &mut self.active_content {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        let hot = if self.tabs_fade.is_styled() {
            self.hot_tab()
        } else {
            None
        };
        if self.tabs_fade.tick(|| hot, dt) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            active = true;
        }
        active
    }
}

impl DockTabGroup {
    fn handle_bar(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // A finger's press takes the touch area around the tab, over the
        // content under the bar. One on focusable content never comes here:
        // the hit test gives it to that content.
        let finger = iron_engine_core::js::events::pointer_is_touch();
        let rect = self.event_group_rect(rect);
        let bar_rect = self.tab_bar_rect(rect);

        // 0. An open context menu gets the event first
        if let Some((target_panel, mut menu)) = self.context_menu.take() {
            if let Some(viewport) = self.menu_viewport() {
                menu.place_in(self.menu_anchor, viewport);
            }
            let res = menu.handle_event(event, rect);
            // A move over the open menu belongs to it even when it changes
            // nothing (the menu ignores moves inside the same item).
            let over_menu = matches!(event.kind, DomEventKind::PointerMove { .. })
                && menu.bounds().contains_point(event.client_x, event.client_y);
            if let Some(action_id) = menu.take_selected() {
                match action_id.as_str() {
                    "close" => {
                        if self.is_closable(&target_panel) {
                            self.pending_action = Some(TabAction::Close(target_panel));
                        }
                    }
                    "close_others" => {
                        let requests: Vec<PanelId> = self
                            .tabs
                            .iter()
                            .filter(|&p| p != &target_panel && self.is_closable(p))
                            .cloned()
                            .collect();
                        self.pending_closes.extend(requests);
                    }
                    "move" => {
                        self.pending_action = Some(TabAction::MoveWithKeyboard(target_panel));
                    }
                    "close_right" => {
                        if let Some(idx) = self.tabs.iter().position(|p| p == &target_panel) {
                            let requests: Vec<PanelId> = self
                                .tabs
                                .iter()
                                .skip(idx + 1)
                                .filter(|p| self.is_closable(p))
                                .cloned()
                                .collect();
                            self.pending_closes.extend(requests);
                        }
                    }
                    _ => {}
                }
                return EventResponse::Consumed;
            } else if menu.is_open() {
                self.context_menu = Some((target_panel, menu));
            }
            if res == EventResponse::Consumed {
                return EventResponse::Consumed;
            }
            if over_menu {
                return res;
            }
        }

        match event.kind {
            DomEventKind::PointerDown { x, y, button } => {
                let pos = LogicalPoint::new(x, y);

                self.pressed_close = None;
                let n_tabs = self.tabs.len();
                for i in 0..n_tabs {
                    let drawn = self.compute_tab_rect(i, bar_rect);
                    let (tab_r, close_r) = if finger {
                        (touch_area(drawn), self.close_touch_target(drawn))
                    } else {
                        (drawn, self.compute_close_target(drawn))
                    };
                    let tab_id = match self.tabs.get(i) {
                        Some(id) => id.clone(),
                        None => break,
                    };

                    // Right click (button == 2) opens the context menu
                    if button == 2 && tab_r.contains_point(pos.x, pos.y) {
                        self.open_context_menu(
                            tab_id.clone(),
                            LayoutRect::new(pos.x, pos.y, 0.0, 0.0),
                        );
                        return EventResponse::Consumed;
                    }

                    if button == 0 && close_r.contains_point(pos.x, pos.y) {
                        let is_closable = self
                            .metadata
                            .get(&tab_id)
                            .map(|m| m.closable)
                            .unwrap_or(true);
                        if is_closable {
                            if finger {
                                // The finger may still drag the tab from here.
                                self.pressed_close = Some(tab_id.clone());
                                self.drag_pending = Some((tab_id, pos));
                            } else {
                                self.pending_action = Some(TabAction::Close(tab_id));
                            }
                            return EventResponse::Consumed;
                        }
                    }

                    if button == 0 && tab_r.contains_point(pos.x, pos.y) {
                        self.select_tab(tab_id.clone());
                        self.drag_pending = Some((tab_id.clone(), pos));
                        self.pending_action = Some(TabAction::Select(tab_id));
                        return EventResponse::Consumed;
                    }
                }
            }

            DomEventKind::Wheel { delta_y, delta_x } => {
                let pos = LogicalPoint::new(event.client_x, event.client_y);
                if bar_rect.contains_point(pos.x, pos.y) {
                    let total_tabs_w = self.tabs.len() as f32 * (self.tab_width() + 2.0);
                    let max_scroll = (total_tabs_w - bar_rect.width).max(0.0);
                    let delta = if delta_x.abs() > delta_y.abs() {
                        delta_x
                    } else {
                        delta_y
                    };
                    let before = self.scroll_offset_x;
                    self.scroll_offset_x = (before - delta).clamp(0.0, max_scroll);
                    // At an edge the wheel goes on to what is around.
                    return if self.scroll_offset_x == before {
                        EventResponse::Ignored
                    } else {
                        EventResponse::Consumed
                    };
                }
            }

            DomEventKind::PointerMove { x, y } => {
                let pos = LogicalPoint::new(x, y);

                if let Some((tab_id, origin)) = self.drag_pending.clone() {
                    if origin.distance_to(pos)
                        >= iron_engine_core::core::drag_drop::drag_threshold_dp()
                    {
                        self.drag_pending = None;
                        self.pressed_close = None;
                        self.pending_action = Some(TabAction::StartDrag {
                            panel: tab_id,
                            origin: (origin.x as i32, origin.y as i32),
                        });
                        return EventResponse::Consumed;
                    }
                }

                self.hovered_close = None;
                self.hovered_tab = None;
                for (i, tab_id) in self.tabs.iter().enumerate() {
                    let tab_r = self.compute_tab_rect(i, bar_rect);
                    let close_r = self.compute_close_target(tab_r);
                    let is_closable = self
                        .metadata
                        .get(tab_id)
                        .map(|m| m.closable)
                        .unwrap_or(true);

                    if is_closable && close_r.contains_point(pos.x, pos.y) {
                        self.hovered_close = Some(tab_id.clone());
                    }
                    if tab_r.contains_point(pos.x, pos.y) {
                        self.hovered_tab = Some(tab_id.clone());
                    }
                }
            }

            DomEventKind::PointerUp { x, y, .. } => {
                self.drag_pending = None;
                if let Some(panel) = self.pressed_close.take() {
                    let released_on_it = self
                        .tabs
                        .iter()
                        .position(|id| *id == panel)
                        .map(|i| self.close_touch_target(self.compute_tab_rect(i, bar_rect)))
                        .is_some_and(|target| target.contains_point(x, y));
                    if released_on_it && self.is_closable(&panel) {
                        self.pending_action = Some(TabAction::Close(panel));
                    }
                    return EventResponse::Consumed;
                }
            }
            DomEventKind::PointerCancel => {
                self.drag_pending = None;
                self.pressed_close = None;
            }

            // The bar is focusable; focus/blur aimed at it
            // do not leak to the content.
            DomEventKind::Focus => {
                self.bar_focused = true;
                return EventResponse::Handled;
            }
            DomEventKind::Blur => {
                self.bar_focused = false;
                return EventResponse::Handled;
            }

            DomEventKind::AccessibilityItem { target, activate } => {
                let hit = self.tabs.iter().find_map(|panel| {
                    let (tab, close) = self.tab_semantic_ids(panel);
                    (tab == target)
                        .then(|| (panel.clone(), false))
                        .or_else(|| (close == target).then(|| (panel.clone(), true)))
                });
                if let Some((panel, close)) = hit {
                    if close {
                        if activate && self.is_closable(&panel) {
                            self.pending_action = Some(TabAction::Close(panel));
                        }
                    } else {
                        self.select_tab(panel.clone());
                        self.pending_action = Some(TabAction::Select(panel));
                    }
                    return EventResponse::Consumed;
                }
            }

            // Keyboard with the bar focused: arrows/Home/End select, Delete
            // asks for closing (the workspace can veto), Shift+F10 or the menu key
            // opens the context menu of the active tab.
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                shift,
            } if self.bar_focused && !self.tabs.is_empty() => {
                let last = self.tabs.len() - 1;
                let current = self.active_index();
                let target = match key_code {
                    vk::ArrowLeft => Some(current.map_or(0, |i| i.saturating_sub(1))),
                    vk::ArrowRight => Some(current.map_or(0, |i| (i + 1).min(last))),
                    vk::Home => Some(0),
                    vk::End => Some(last),
                    _ => None,
                };
                if let Some(panel) = target.and_then(|index| self.tabs.get(index).cloned()) {
                    self.select_tab(panel.clone());
                    self.pending_action = Some(TabAction::Select(panel));
                    return EventResponse::Consumed;
                }
                match key_code {
                    vk::Delete => {
                        if let Some(active) = self.active_tab.clone() {
                            if self.is_closable(&active) {
                                self.pending_action = Some(TabAction::Close(active));
                            }
                        }
                        return EventResponse::Consumed;
                    }
                    vk::F10 if shift => {
                        if let (Some(i), Some(active)) = (current, self.active_tab.clone()) {
                            let anchor = self.compute_tab_rect(i, bar_rect);
                            self.open_context_menu(active, anchor);
                        }
                        return EventResponse::Consumed;
                    }
                    vk::ContextMenu => {
                        if let (Some(i), Some(active)) = (current, self.active_tab.clone()) {
                            let anchor = self.compute_tab_rect(i, bar_rect);
                            self.open_context_menu(active, anchor);
                        }
                        return EventResponse::Consumed;
                    }
                    // The focused tab is the active one: Enter and Space activate it.
                    vk::Enter | vk::Space => {
                        if let Some(active) = self.active_tab.clone() {
                            self.select_tab(active.clone());
                            self.pending_action = Some(TabAction::Select(active));
                        }
                        return EventResponse::Consumed;
                    }
                    _ => {}
                }
            }

            DomEventKind::KeyDown {
                key_code,
                ctrl,
                shift,
                ..
            } => {
                // Ctrl+Tab / Ctrl+Shift+Tab shortcut to cycle tabs
                if ctrl && key_code == vk::Tab {
                    let next = if shift {
                        self.cycle_prev_tab()
                    } else {
                        self.cycle_next_tab()
                    };
                    if let Some(p) = next {
                        self.pending_action = Some(TabAction::Select(p));
                    }
                    return EventResponse::Consumed;
                }

                // Ctrl+Shift+M on the focused bar moves the active tab with
                // the keyboard (the workspace starts the move).
                if ctrl && shift && key_code == vk::M && self.bar_focused {
                    if let Some(active) = self.active_tab.clone() {
                        self.pending_action = Some(TabAction::MoveWithKeyboard(active));
                        return EventResponse::Consumed;
                    }
                }

                // Ctrl+W shortcut to close the active tab

                if ctrl && (key_code == vk::W || key_code == vk::F8) {
                    if let Some(active) = self.active_tab.clone() {
                        if self.is_closable(&active) {
                            self.pending_action = Some(TabAction::Close(active));
                            return EventResponse::Consumed;
                        }
                    }
                }
            }

            _ => {}
        }

        // If the tab bar did not consume the event, dispatch it to the active content
        let c_rect = self.content_rect(rect);
        if let Some(content) = self.active_content.first_mut() {
            return content.handle_event(event, c_rect);
        }

        EventResponse::Ignored
    }
}
