//! # MD3 Context Menus and Tooltips
//!
//! Md3ContextMenu and Md3Tooltip for action popovers in the Top Layer.

use crate::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::layout::NodeId;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::keyboard::{key_platform, KeyChord};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};

use super::menu_cascade::{
    item_node, level_size, paint_item, paint_item_text, paint_surface, parse_mnemonic, row_state,
    separator_node, toggle, ItemState, MenuIds, MenuMetrics, MenuRowKey, RowFade, RowStyle,
    MENU_NODE,
};
use super::menu_nav::{edge, focusable, menu_key, step, LetterHit, MenuKey, MenuTypeAhead};
use md3_design::app_style::{InteractionState, StyleSlot};

// Standard-density defaults. Widgets read the theme's value through
// `UiMetrics::components()` (IronDesign `ComponentMetrics`).
/// Height of each menu item, in dp (MD3 token).
pub const MENU_ITEM_HEIGHT_DP: f32 = md3_design::ComponentMetrics::MATERIAL3.menu.item_height;
/// Minimum menu width, in dp.
pub const MENU_MIN_WIDTH_DP: f32 = md3_design::ComponentMetrics::MATERIAL3.menu.min_width;
/// Vertical menu padding, in dp.
pub const MENU_PADDING_VERTICAL_DP: f32 = md3_design::ComponentMetrics::MATERIAL3
    .menu
    .vertical_padding;

/// A single action item of a context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Md3MenuItem {
    /// Item identifier.
    pub id: String,
    /// Displayed label.
    pub label: String,
    /// Second line under the label, in a smaller style
    /// ([`with_supporting_text`](Self::with_supporting_text)).
    pub supporting_text: Option<String>,
    /// Shortcut displayed next to the label, if any.
    pub shortcut: Option<String>,
    /// Marks a destructive action (error highlight).
    pub is_destructive: bool,
    /// Marks a disabled item.
    pub is_disabled: bool,
    /// Submenu items; empty for an ordinary item.
    pub children: Vec<Md3MenuItem>,
    /// Action, checkbox, radio, or separator.
    pub kind: MenuItemKind,
    /// State of `Check` and `Radio`.
    pub checked: bool,
    /// Accelerator (shortcut) that triggers the item while the menus are closed.
    pub accelerator: Option<KeyChord>,
    /// Leading icon (Material Symbol name).
    pub leading_icon: Option<String>,
    /// Trailing icon (Material Symbol name).
    pub trailing_icon: Option<String>,
}

/// Kind of an [`Md3MenuItem`] in the menu bar and in the tiered menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuItemKind {
    /// Ordinary item (or one that opens a submenu).
    #[default]
    Action,
    /// Toggles `checked` (`MenuItemCheckBox`).
    Check,
    /// Exclusive among the neighboring radios, up to a separator (`MenuItemRadio`).
    Radio,
    /// Dividing line, not focusable.
    Separator,
}

impl Md3MenuItem {
    /// Creates an item with an identifier and a label.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            supporting_text: None,
            shortcut: None,
            is_destructive: false,
            is_disabled: false,
            children: Vec::new(),
            kind: MenuItemKind::Action,
            checked: false,
            accelerator: None,
            leading_icon: None,
            trailing_icon: None,
        }
    }

    /// A second line under the label that says more about the action
    /// (`body-small`, `on_surface_variant`): the row grows to hold it, and
    /// screen readers get it as the item's description. One line, clipped
    /// at the label's width.
    /// ```
    /// use iron_controls::menus::menu::Md3MenuItem;
    ///
    /// let item = Md3MenuItem::new("export", "Export")
    ///     .with_supporting_text("Saves a copy as PDF");
    /// assert_eq!(item.supporting_text.as_deref(), Some("Saves a copy as PDF"));
    /// ```
    pub fn with_supporting_text(mut self, text: impl Into<String>) -> Self {
        self.supporting_text = Some(text.into());
        self
    }

    /// Leading icon (Material Symbol name, 24dp, `on_surface_variant`).
    pub fn with_leading_icon(mut self, symbol: impl Into<String>) -> Self {
        self.leading_icon = Some(symbol.into());
        self
    }

    /// Trailing icon (Material Symbol name, 24dp), drawn at the end
    /// of the row after the shortcut text.
    pub fn with_trailing_icon(mut self, symbol: impl Into<String>) -> Self {
        self.trailing_icon = Some(symbol.into());
        self
    }

    /// The item opens a submenu (Right, Enter, click or hover).
    pub fn with_submenu(mut self, children: Vec<Md3MenuItem>) -> Self {
        self.children = children;
        self
    }

    /// Whether the item opens a submenu.
    pub fn has_submenu(&self) -> bool {
        !self.children.is_empty()
    }

    /// Toggling item (`MenuItemCheckBox`).
    pub fn checkbox(id: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        let mut item = Self::new(id, label);
        item.kind = MenuItemKind::Check;
        item.checked = checked;
        item
    }

    /// Item exclusive among the neighboring radios (`MenuItemRadio`).
    pub fn radio(id: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        let mut item = Self::new(id, label);
        item.kind = MenuItemKind::Radio;
        item.checked = checked;
        item
    }

    /// Separator (not focusable, not actionable).
    pub fn separator() -> Self {
        let mut item = Self::new("", "");
        item.kind = MenuItemKind::Separator;
        item
    }

    /// Whether the item is a separator.
    pub fn is_separator(&self) -> bool {
        self.kind == MenuItemKind::Separator
    }

    /// Accelerator; the shortcut text becomes that of the chord.
    pub fn with_accelerator(mut self, chord: KeyChord) -> Self {
        // With the platform symbol of the UI thread (⌘ on macOS).
        self.shortcut = Some(chord.display(key_platform()));
        self.accelerator = Some(chord);
        self
    }

    /// Sets the shortcut displayed next to the label.
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Marks the item as destructive.
    pub fn destructive(mut self) -> Self {
        self.is_destructive = true;
        self
    }

    /// Marks the item as disabled.
    pub fn disabled(mut self) -> Self {
        self.is_disabled = true;
        self
    }
}

/// Floating context menu in the Material Design 3 style.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3ContextMenu {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    // What the menu draws is private, read through getters and
    // changed through setters that mark: layout and paint are retained by
    // marks alone (they were compared through keys, hashing every item, on
    // every query of `layout_clean`).
    x: f32,
    y: f32,
    width: f32,
    items: Vec<Md3MenuItem>,
    is_open: bool,
    hovered_index: Option<usize>,
    selected_id: Option<String>,
    max_height: Option<f32>,
    scroll_offset: f32,
    /// Viewport of the last placement (submenus are placed within it).
    viewport: LayoutRect,
    /// `set_rtl` forces RTL; otherwise the value comes from the ctx at layout.
    forced_rtl: bool,
    rtl: bool,
    /// Open submenu and the index of the item that opened it.
    submenu: Option<(usize, Box<Md3ContextMenu>)>,
    /// The switch of item delayed by the safe triangle (shared with
    /// the cascade menus).
    triangle: super::menu_cascade::SafeTriangle<usize>,
    /// Type-ahead search (shared menu machine).
    typeahead: MenuTypeAhead,
    /// Stable virtual ids per index path (items and levels).
    node_ids: MenuIds,
    /// Accessible name of the `Menu` node (standalone context menu).
    label: Option<String>,
    /// The name's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    /// The lit item came from the keyboard (focus layer and ring).
    keyboard: bool,
    /// Item under the pressed pointer (pressed-state layer).
    pressed: Option<usize>,
    /// Glass on the navigation layer, read from the layout context.
    glass: bool,
    /// Floating surfaces of the last paint (they become glass).
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
    /// Explicit changes over the theme's `Menu` slot (the submenus take them).
    style: crate::widget_kit::style::StyleOverride,
    /// Style by state of the rows ([`StyleSlot::MenuItem`]), of this menu
    /// and of its open submenus; kept by the root menu.
    rows: RowFade<MenuRowKey>,
    /// Open at its point across the app's rebuild (`popup_carry`).
    carry: crate::widget_kit::popup_carry::OpenCarry,
    retained: Retained,
    /// Rows and natural width measured once for their inputs.
    measured: MenuMeasure,
}

/// The rows of a menu measured once for (items, width, metrics),
/// heights and wrapped label lines, and its natural width for (items,
/// metrics). Every reader (`bounds`, `content_height`, `item_rects`,
/// `item_rect`, the paint) wrapped every label again; one pointer move
/// wrapped each label four times or more. Keyed by hashes of what they read
/// (placement writes the width without a setter). Bookkeeping, not state:
/// two menus compare equal whatever they have measured.
#[derive(Debug, Clone, Default)]
struct MenuMeasure {
    rows: RefCell<Option<Rc<MeasuredRows>>>,
    natural: Cell<Option<(u64, iron_engine_core::core::metrics::UiMetrics, f32)>>,
}

impl PartialEq for MenuMeasure {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug)]
struct MeasuredRows {
    key: u64,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    heights: Vec<f32>,
    /// Wrapped label of each row (empty for a separator).
    lines: Vec<Vec<String>>,
}

impl Md3ContextMenu {
    style_override_builders!(method touch);

    /// What the rows read of the items (labels, shortcuts, kinds,
    /// icons, submenus).
    fn items_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.items.len().hash(&mut hasher);
        for item in &self.items {
            item.label.hash(&mut hasher);
            item.supporting_text.hash(&mut hasher);
            item.shortcut.hash(&mut hasher);
            (item.kind as u8).hash(&mut hasher);
            item.leading_icon.hash(&mut hasher);
            item.trailing_icon.hash(&mut hasher);
            item.children.len().hash(&mut hasher);
        }
        hasher.finish()
    }

    /// The rows measured for the current items, width and metrics
    /// (once; see [`MenuMeasure`]).
    fn rows(&self) -> Rc<MeasuredRows> {
        let key = iron_engine_core::layout::layout_key(&(self.items_key(), self.width.to_bits()));
        if let Ok(cached) = self.measured.rows.try_borrow() {
            if let Some(rows) = cached
                .as_ref()
                .filter(|rows| rows.key == key && rows.metrics == self.metrics)
            {
                return rows.clone();
            }
        }
        let mm = self.mm();
        let lead = mm.lead(&self.items);
        let row = LayoutRect::new(0.0, 0.0, self.width, mm.item);
        let mut heights = Vec::with_capacity(self.items.len());
        let mut lines = Vec::with_capacity(self.items.len());
        for item in &self.items {
            if item.is_separator() {
                heights.push(mm.separator);
                lines.push(Vec::new());
                continue;
            }
            let wrapped = mm.wrapped(item, row, lead);
            heights.push(mm.wrapped_height(item, wrapped.len()));
            lines.push(wrapped);
        }
        let rows = Rc::new(MeasuredRows {
            key,
            metrics: self.metrics,
            heights,
            lines,
        });
        if let Ok(mut cached) = self.measured.rows.try_borrow_mut() {
            *cached = Some(rows.clone());
        }
        rows
    }

    /// Marks a change, unless every bit is already pending (a popup clone placed
    /// on every paint starts fully dirty and must not bump the global counter).
    fn touch(&self, kinds: Dirty) {
        if !self.retained.flags().get().contains(kinds | Dirty::TICK) {
            self.retained.mark(kinds);
        }
    }

    /// Creates a menu with the given items.
    /// ```
    /// use iron_controls::menus::menu::{Md3ContextMenu, Md3MenuItem};
    ///
    /// let menu = Md3ContextMenu::new(vec![Md3MenuItem::new("recortar", "Recortar")]);
    /// # let _ = menu;
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(items: Vec<Md3MenuItem>) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            x: 0.0,
            y: 0.0,
            width: MENU_MIN_WIDTH_DP,
            items,
            is_open: false,
            hovered_index: None,
            selected_id: None,
            max_height: None,
            scroll_offset: 0.0,
            viewport: LayoutRect::default(),
            forced_rtl: false,
            rtl: false,
            submenu: None,
            triangle: Default::default(),
            typeahead: MenuTypeAhead::default(),
            node_ids: MenuIds::default(),
            label: None,
            label_bind: None,
            keyboard: false,
            pressed: None,
            glass: false,
            surfaces: Default::default(),
            style: Default::default(),
            rows: RowFade::default(),
            carry: crate::widget_kit::popup_carry::OpenCarry::new("context menu"),
            retained: Retained::new(),
            measured: MenuMeasure::default(),
        }
    }

    with_id_builder!();

    /// Horizontal position of the menu.
    pub fn x(&self) -> f32 {
        self.x
    }

    /// Vertical position of the menu.
    pub fn y(&self) -> f32 {
        self.y
    }

    /// Width of the menu.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Menu items.
    pub fn items(&self) -> &[Md3MenuItem] {
        &self.items
    }

    /// Whether the menu is open.
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Index of the lit item (under the pointer or the keyboard), if any.
    pub fn hovered_index(&self) -> Option<usize> {
        self.hovered_index
    }

    /// Lights item `index` (or none) without opening its submenu; repaints.
    pub fn set_hovered_index(&mut self, index: Option<usize>) {
        if self.hovered_index != index {
            self.hovered_index = index;
            self.touch(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Identifier of the last selected item.
    pub fn selected_id(&self) -> Option<&str> {
        self.selected_id.as_deref()
    }

    /// Maximum menu height; `None` for no limit.
    pub fn max_height(&self) -> Option<f32> {
        self.max_height
    }

    /// Scroll offset of the menu.
    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    /// Floating surfaces of the last paint.
    pub(crate) fn surfaces(&self) -> &crate::widget_kit::glass_chrome::SurfaceMarks {
        &self.surfaces
    }

    /// A copy drawn as open (the popup host paints a closed menu while it
    /// fades out). The copy starts with no marks of its own (a clone of the
    /// marks begins afresh); nothing is marked on `self`.
    pub(crate) fn opened_copy(&self) -> Self {
        let mut menu = self.clone();
        menu.is_open = true;
        menu
    }

    /// Sets the menu X coordinate.
    pub fn set_x(&mut self, x: f32) {
        self.x = x;
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Sets the menu X coordinate (builder).
    pub fn with_x(mut self, x: f32) -> Self {
        self.set_x(x);
        self
    }

    /// Sets the menu Y coordinate.
    pub fn set_y(&mut self, y: f32) {
        self.y = y;
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Sets the menu Y coordinate (builder).
    pub fn with_y(mut self, y: f32) -> Self {
        self.set_y(y);
        self
    }

    /// Sets the menu width.
    pub fn set_width(&mut self, width: f32) {
        self.width = width;
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Sets the menu width (builder).
    pub fn with_width(mut self, width: f32) -> Self {
        self.set_width(width);
        self
    }

    /// Sets the items; the keyboard highlight is cleared.
    pub fn set_items(&mut self, items: Vec<Md3MenuItem>) {
        self.items = items;
        self.hovered_index = None;
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Sets the items (builder).
    pub fn with_items(mut self, items: Vec<Md3MenuItem>) -> Self {
        self.set_items(items);
        self
    }

    /// Sets the id of the selected item (`None` clears it).
    pub fn set_selected_id(&mut self, selected_id: Option<String>) {
        self.selected_id = selected_id;
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Sets the id of the selected item (builder).
    pub fn with_selected_id(mut self, selected_id: Option<String>) -> Self {
        self.set_selected_id(selected_id);
        self
    }

    /// Sets the maximum height (`None` = no limit).
    pub fn set_max_height(&mut self, max_height: Option<f32>) {
        self.max_height = max_height;
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Sets the maximum height (builder).
    pub fn with_max_height(mut self, max_height: Option<f32>) -> Self {
        self.set_max_height(max_height);
        self
    }

    /// Sets the UI metrics used in layout.
    pub fn set_ui_metrics(&mut self, metrics: iron_engine_core::core::metrics::UiMetrics) {
        if self.metrics != metrics {
            self.metrics = metrics;
            self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }
    /// M3 measurements shared with the cascading menus.
    pub(crate) fn mm(&self) -> MenuMetrics {
        MenuMetrics::new(self.metrics)
    }
    fn vertical_padding(&self) -> f32 {
        self.mm().pad
    }

    /// Accessible name of the `Menu` node of a standalone context menu
    /// (`aria-label`). The menu button and the breadcrumb use their own label.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT | Dirty::TEXT));
        self
    }

    /// See [`Self::with_label`].
    pub fn set_label(&mut self, label: Option<String>) {
        self.label = label;
        self.touch(Dirty::PAINT | Dirty::TEXT);
    }

    /// Activates item `index`, toggling check and radio marks. Returns
    /// `false` for separators and disabled items, which are inert.
    fn activate(&mut self, index: usize) -> bool {
        if !self.items.get(index).is_some_and(focusable) {
            return false;
        }
        crate::widget_kit::feedback::tap();
        self.selected_id = toggle(&mut self.items, index);
        self.dismiss();
        true
    }

    /// Height of each row (items with long labels wrap and grow;
    /// dividers have the M3 divider height). Measured once.
    fn row_heights(&self) -> Rc<MeasuredRows> {
        self.rows()
    }
    /// Opens the menu at position (x, y).
    pub fn show(&mut self, x: f32, y: f32) {
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.x = x;
        self.y = y;
        self.is_open = true;
        self.carry.set_point([x, y]);
        let label = self.label.clone().unwrap_or_default();
        self.carry.note(self.id, true, || label);
        self.hovered_index = None;
        self.selected_id = None;
        self.scroll_offset = 0.0;
        self.submenu = None;
        self.typeahead.clear();
        self.keyboard = false;
        self.pressed = None;
    }

    /// Positions the menu against the viewport. Opens below the anchor
    /// (a point is a zero-size anchor) and flips upward when it does not
    /// fit; clamps x/y to the viewport, the width to the viewport, and the height with
    /// scrolling. Used by `Md3MenuButton` and by the tab context menu.
    ///
    /// The rule is [`Anchored::MENU`]; this method only measures the content.
    pub fn place_in(&mut self, anchor: LayoutRect, viewport: LayoutRect) {
        self.place_with(Anchored::MENU, anchor, viewport);
    }

    /// Text direction used to place the menu and the submenus.
    pub fn set_rtl(&mut self, rtl: bool) {
        self.forced_rtl = rtl;
        self.rtl = rtl;
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Natural M3 width: the widest item (icon, label, shortcut, arrow),
    /// between the minimum width and the token maximum.
    fn natural_width(&self) -> f32 {
        // Measured once for the items and metrics.
        let key = self.items_key();
        if let Some((k, metrics, width)) = self.measured.natural.get() {
            if k == key && metrics == self.metrics {
                return width;
            }
        }
        let width = level_size(&self.items, &self.mm()).0;
        self.measured.natural.set(Some((key, self.metrics, width)));
        width
    }

    fn content_height(&self) -> f32 {
        self.vertical_padding() * 2.0 + self.row_heights().heights.iter().sum::<f32>()
    }

    /// Placement by any [`Anchored`] rule (the submenu uses `SUBMENU`).
    pub fn place_with(&mut self, rule: Anchored, anchor: LayoutRect, viewport: LayoutRect) {
        // The item height depends on the width (labels wrap): the width is
        // settled first and the height measured with it.
        let placed_before = (
            self.x,
            self.y,
            self.width,
            self.max_height,
            self.scroll_offset,
        );
        self.width = self.natural_width().min(viewport.width.max(0.0));
        let placement = rule.resolve(
            anchor,
            (self.width, self.content_height()),
            viewport,
            self.rtl,
        );
        self.width = placement.rect.width;
        self.max_height = Some(placement.max_height);
        self.scroll_offset = self.scroll_offset.clamp(0.0, self.max_scroll());
        self.x = placement.rect.x;
        self.y = placement.rect.y;
        self.viewport = viewport;
        self.place_submenu();
        if placed_before
            != (
                self.x,
                self.y,
                self.width,
                self.max_height,
                self.scroll_offset,
            )
        {
            self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    fn place_submenu(&mut self) {
        let Some(index) = self.submenu.as_ref().map(|(i, _)| *i) else {
            return;
        };
        // The submenu's first item lines up with its parent item.
        let item = self.item_rect(index);
        let anchor = LayoutRect::new(
            item.x,
            item.y - self.vertical_padding(),
            item.width,
            item.height,
        );
        let (viewport, metrics, rtl) = (self.viewport, self.metrics, self.rtl);
        if let Some((_, sub)) = self.submenu.as_mut() {
            sub.set_ui_metrics(metrics);
            sub.rtl = rtl;
            sub.place_with(Anchored::SUBMENU, anchor, viewport);
        }
    }

    /// Opens the submenu of item `index` (if it has children). `highlight_first`
    /// lights the first enabled item (opened by keyboard).
    pub fn open_submenu(&mut self, index: usize, highlight_first: bool) -> bool {
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        let Some(item) = self
            .items
            .get(index)
            .filter(|i| i.has_submenu() && !i.is_disabled)
        else {
            return false;
        };
        if !self.submenu.as_ref().is_some_and(|(i, _)| *i == index) {
            let mut sub = Md3ContextMenu::new(item.children.clone());
            sub.is_open = true;
            self.submenu = Some((index, Box::new(sub)));
        }
        self.hovered_index = Some(index);
        if let Some((_, sub)) = self.submenu.as_mut() {
            sub.keyboard = highlight_first;
            if highlight_first {
                sub.hovered_index = sub.items.iter().position(focusable);
            }
        }
        self.place_submenu();
        true
    }

    /// Closes the deepest open submenu. `false` when there is no submenu.
    pub fn close_deepest_submenu(&mut self) -> bool {
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        match self.submenu.as_mut() {
            None => false,
            Some((_, sub)) => {
                if !sub.close_deepest_submenu() {
                    self.submenu = None;
                }
                true
            }
        }
    }

    /// Open submenu, with the index of the parent item.
    pub fn open_submenu_ref(&self) -> Option<(usize, &Md3ContextMenu)> {
        self.submenu.as_ref().map(|(i, sub)| (*i, sub.as_ref()))
    }

    /// Rectangles of the menu and the open submenus, from shallowest to deepest (recursive
    /// popup hit boxes).
    pub fn popup_rects(&self, out: &mut Vec<LayoutRect>) {
        if !self.is_open {
            return;
        }
        out.push(self.bounds());
        if let Some((_, sub)) = &self.submenu {
            sub.popup_rects(out);
        }
    }

    fn contains_deep(&self, x: f32, y: f32) -> bool {
        self.bounds().contains_point(x, y)
            || self
                .submenu
                .as_ref()
                .is_some_and(|(_, sub)| sub.contains_deep(x, y))
    }

    /// Keys and pointer events over the open submenu go to it. `None` lets this
    /// menu handle the event.
    fn route_to_submenu(&mut self, event: &DomEvent, rect: LayoutRect) -> Option<EventResponse> {
        let rtl = self.rtl;
        let (_, sub) = self.submenu.as_mut()?;
        let response = match event.kind {
            DomEventKind::KeyDown { .. } => {
                if matches!(menu_key(event, rtl), Some(MenuKey::Close | MenuKey::Escape)) {
                    // Left (or Escape) closes only the deepest submenu.
                    if !sub.close_deepest_submenu() {
                        self.submenu = None;
                    }
                    return Some(EventResponse::Consumed);
                }
                sub.handle_event(event, rect)
            }
            DomEventKind::PointerMove { .. }
            | DomEventKind::PointerDown { .. }
            | DomEventKind::Click
            | DomEventKind::Wheel { .. }
                if sub.contains_deep(event.client_x, event.client_y) =>
            {
                sub.handle_event(event, rect)
            }
            _ => return None,
        };
        self.adopt_submenu_selection();
        Some(response)
    }

    /// Keyboard of this level through the shared menu machine
    /// ([`super::menu_nav`]): arrows with wraparound skipping separators and
    /// disabled items, Home/End, Enter/Space activate (or open the submenu), the
    /// arrow pointing away from the start of the text opens the submenu (mirrored in RTL),
    /// Escape closes, letters use the mnemonic (`&`) or type-ahead search.
    fn key(&mut self, event: &DomEvent) -> EventResponse {
        let Some(key) = menu_key(event, self.rtl) else {
            return EventResponse::Ignored;
        };
        self.keyboard = true;
        match key {
            MenuKey::Step(down) => {
                if self.items.iter().any(focusable) {
                    self.hovered_index = step(&self.items, self.hovered_index, down);
                    self.reveal_hovered();
                }
                EventResponse::Consumed
            }
            MenuKey::Edge(first) => {
                self.hovered_index = edge(&self.items, first);
                self.reveal_hovered();
                EventResponse::Consumed
            }
            MenuKey::HeldActivate => EventResponse::Consumed,
            MenuKey::Activate => {
                if let Some(i) = self.hovered_index {
                    if !self.open_submenu(i, true) {
                        self.activate(i);
                    }
                }
                EventResponse::Consumed
            }
            MenuKey::Open => match self.hovered_index {
                Some(i) => {
                    if self.open_submenu(i, true) {
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    }
                }
                None => EventResponse::Ignored,
            },
            MenuKey::Escape => {
                self.dismiss();
                EventResponse::Consumed
            }
            MenuKey::Close | MenuKey::Tab => EventResponse::Ignored,
            MenuKey::Letter(c) => {
                match self.typeahead.letter(&self.items, self.hovered_index, c) {
                    LetterHit::Mnemonic(i) => {
                        self.hovered_index = Some(i);
                        if !self.open_submenu(i, true) {
                            self.activate(i);
                        }
                    }
                    LetterHit::Search(found) => {
                        if found.is_some() {
                            self.hovered_index = found;
                            self.reveal_hovered();
                        }
                    }
                }
                EventResponse::Consumed
            }
        }
    }

    /// A choice made in a submenu bubbles up to this menu, which then closes.
    fn adopt_submenu_selection(&mut self) {
        let chosen = self
            .submenu
            .as_mut()
            .and_then(|(_, sub)| sub.selected_id.take());
        if let Some(id) = chosen {
            self.selected_id = Some(id);
            self.dismiss();
        }
    }

    /// Closes the menu without selecting anything.
    pub fn dismiss(&mut self) {
        self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.is_open = false;
        self.carry.note(self.id, false, String::new);
        self.pressed = None;
        self.keyboard = false;
        self.hovered_index = None;
        self.submenu = None;
    }

    /// Returns and clears the identifier of the selected item.
    pub fn take_selected(&mut self) -> Option<String> {
        self.touch(Dirty::PAINT | Dirty::TEXT);
        self.selected_id.take()
    }

    /// The scrollbar thumb painted when the items do not fit the
    /// menu height (`max_height`): `None` while everything fits.
    pub fn scrollbar_thumb(&self) -> Option<LayoutRect> {
        super::menu_cascade::scroll_thumb(
            self.bounds(),
            self.content_height(),
            self.scroll_offset,
            self.rtl,
            &self.mm().scroll,
        )
    }

    /// Menu rectangle.
    pub fn bounds(&self) -> LayoutRect {
        let h = self.content_height();
        LayoutRect::new(
            self.x,
            self.y,
            self.width,
            self.max_height.map_or(h, |limit| h.min(limit.max(0.0))),
        )
    }

    /// Rectangle of the item at index `index`.
    pub fn item_rect(&self, index: usize) -> LayoutRect {
        self.item_rects()
            .nth(index)
            .unwrap_or_else(|| LayoutRect::new(self.x, self.y, self.width, 0.0))
    }
    /// One measurement pass for a full traversal (including accessible virtual nodes).
    pub fn item_rects(&self) -> impl Iterator<Item = LayoutRect> + '_ {
        let mut y = self.y + self.vertical_padding() - self.scroll_offset;
        let (x, width) = (self.x, self.width);
        let rows = self.row_heights();
        (0..rows.heights.len()).map(move |i| {
            let h = rows.heights.get(i).copied().unwrap_or(0.0);
            let r = LayoutRect::new(x, y, width, h);
            y += h;
            r
        })
    }
}

impl Md3ContextMenu {
    /// Maximum possible scroll.
    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.bounds().height).max(0.0)
    }
    /// Scrolls the menu to make the item under the pointer visible.
    pub fn reveal_hovered(&mut self) {
        self.touch(Dirty::PAINT | Dirty::TEXT);
        if let Some(i) = self.hovered_index {
            let r = self.item_rect(i);
            let bounds = self.bounds();
            if r.y < bounds.y + self.vertical_padding() {
                self.scroll_offset -= bounds.y + self.vertical_padding() - r.y;
            }
            if r.y + r.height > bounds.y + bounds.height - self.vertical_padding() {
                self.scroll_offset +=
                    r.y + r.height - (bounds.y + bounds.height - self.vertical_padding());
            }
            self.scroll_offset = self.scroll_offset.clamp(0.0, self.max_scroll());
        }
    }
}

impl Md3ContextMenu {
    /// Path (indices) of the lit item at the deepest open level.
    pub(crate) fn active_path(&self) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        let mut level = self;
        let mut found = None;
        loop {
            if let Some(i) = level.hovered_index {
                let mut p = path.clone();
                p.push(i);
                found = Some(p);
            }
            match &level.submenu {
                Some((i, sub)) => {
                    path.push(*i);
                    level = sub;
                }
                None => return found,
            }
        }
    }

    /// Nodes of this level's items (typed roles, `toggled`, position
    /// without separators, `has_popup` + `expanded`), nested in `parent`
    /// (`None`: directly under the widget, whose own node is the menu), and,
    /// for the open submenu, a `Menu` node (key `path + MENU_NODE`) beside the
    /// item that opens it with its items nested inside it (APG menu). The
    /// key of an item is the index path leading to it. Does not depend on layout.
    pub(crate) fn push_tree_nodes(
        &self,
        parent: Option<WidgetId>,
        path: &mut Vec<usize>,
        id_of: &mut dyn FnMut(&[usize]) -> WidgetId,
        out: &mut Vec<AccessibleNode>,
    ) {
        let nest = |node: AccessibleNode| match parent {
            Some(p) => node.with_virtual_parent(p),
            None => node,
        };
        let bounds = self.bounds();
        let size = self.items.iter().filter(|i| !i.is_separator()).count();
        let open = self.submenu.as_ref().map(|(i, _)| *i);
        let mut pos = 0;
        for (i, (item, rect)) in self.items.iter().zip(self.item_rects()).enumerate() {
            if item.is_separator() {
                path.push(i);
                let id = id_of(path);
                path.pop();
                out.push(nest(separator_node(id, rect.intersect(bounds))));
                continue;
            }
            pos += 1;
            path.push(i);
            let id = id_of(path);
            path.pop();
            out.push(nest(item_node(
                item,
                id,
                rect.intersect(bounds),
                pos,
                size,
                Some(open == Some(i)),
            )));
        }
        if let Some((i, sub)) = &self.submenu {
            path.push(*i);
            path.push(MENU_NODE);
            let menu_id = id_of(path);
            path.pop();
            let label = self
                .items
                .get(*i)
                .map(|it| parse_mnemonic(&it.label).text)
                .unwrap_or_default();
            out.push(nest(
                AccessibleNode::new(menu_id, AccessibilityRole::Menu, sub.bounds())
                    .with_label(label),
            ));
            sub.push_tree_nodes(Some(menu_id), path, id_of, out);
            path.pop();
        }
    }
}

/// The tree of a menu opened by another widget (a menu button, a
/// breadcrumb's overflow, a message's actions): the `Menu` node has the key
/// `[MENU_NODE]`; an item's key is the index path leading to it.
impl crate::widget_kit::menu_nodes::MenuNodes for Md3ContextMenu {
    fn menu_link(
        &self,
        id_of: &mut dyn FnMut(&[usize]) -> WidgetId,
    ) -> crate::widget_kit::menu_nodes::MenuLink {
        let menu = id_of(&[MENU_NODE]);
        let active = self.active_path().map(|p| id_of(&p));
        crate::widget_kit::menu_nodes::MenuLink::new(menu, active)
    }

    fn push_menu_nodes(
        &self,
        label: &str,
        id_of: &mut dyn FnMut(&[usize]) -> WidgetId,
        out: &mut Vec<AccessibleNode>,
    ) -> crate::widget_kit::menu_nodes::MenuLink {
        let link = self.menu_link(id_of);
        let mut node = AccessibleNode::new(link.menu, AccessibilityRole::Menu, self.bounds())
            .with_label(self.label.clone().unwrap_or_else(|| label.to_owned()));
        node.active_descendant = link.active_descendant;
        out.push(node);
        self.push_tree_nodes(Some(link.menu), &mut Vec::new(), id_of, out);
        link
    }
}

impl Md3ContextMenu {
    /// Paints the menu and its open submenus; the submenus take the style of
    /// the menu they came out of.
    fn paint(
        &self,
        style: &crate::widget_kit::style::StyleOverride,
        rows: RowStyle<'_>,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.surfaces.begin(instances.len());
        if !self.is_open || self.items.is_empty() {
            return;
        }
        // M3 container and items through the shared menu painter.
        let mm = self.mm();
        let bounds = self.bounds();
        let eff_clip = clip.intersect(rect);
        paint_surface(
            bounds,
            eff_clip,
            theme,
            true,
            style,
            &self.surfaces,
            instances,
        );
        let item_clip = eff_clip.intersect(bounds);
        let lead = mm.lead(&self.items);
        let open = self.submenu.as_ref().map(|(i, _)| *i);
        for (i, (item, r)) in self.items.iter().zip(self.item_rects()).enumerate() {
            let st = self.item_state(i, open);
            let mix = rows.mix(theme, item, r.height, i, st);
            paint_item(
                item, r, lead, &mm, theme, item_clip, st, self.rtl, &mix, instances,
            );
        }

        // The open submenu paints above its parent, clipped by the same viewport.
        if let Some((_, sub)) = &self.submenu {
            sub.paint(style, rows.deeper(), sub.bounds(), clip, theme, instances);
            self.surfaces.absorb(&sub.surfaces);
        }
    }

    /// The state row `i` is painted in; `open` is the row whose submenu is
    /// open (it stays lit).
    fn item_state(&self, i: usize, open: Option<usize>) -> ItemState {
        let lit = self.hovered_index == Some(i);
        ItemState {
            hovered: lit || open == Some(i),
            focus_visible: lit && self.keyboard,
            pressed: self.pressed == Some(i),
        }
    }

    /// The hot row for the style by state, `depth` levels below the root:
    /// the lit row of the deepest open menu that has one.
    fn hot_row(&self, depth: usize) -> Option<(MenuRowKey, InteractionState)> {
        if !self.is_open {
            return None;
        }
        let deeper = self
            .submenu
            .as_ref()
            .and_then(|(_, sub)| sub.hot_row(depth + 1));
        if deeper.is_some() {
            return deeper;
        }
        let i = self.hovered_index?;
        let item = self.items.get(i)?;
        let open = self.submenu.as_ref().map(|(i, _)| *i);
        Some(((depth, i), row_state(item, self.item_state(i, open))))
    }

    /// Records whether the rows have state patches in the theme of `ctx` or
    /// on the instance. The menu's own `layout` does it; an owner that paints
    /// the menu without laying it out (a popup host) calls it from its own.
    pub(crate) fn sync_rows(&mut self, ctx: &CssContext) {
        if self.rows.sync(StyleSlot::MenuItem, &self.style, ctx) {
            self.touch(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Whether a [`Self::tick_rows`] would change nothing now.
    pub(crate) fn rows_idle(&self) -> bool {
        self.rows.is_idle(|| self.hot_row(0))
    }

    /// Advances the style change of the hot row; `true` while it runs (the
    /// menu is marked for paint).
    pub(crate) fn tick_rows(&mut self, dt: f32) -> bool {
        let hot = self.rows.is_styled().then(|| self.hot_row(0)).flatten();
        let fading = self.rows.tick(|| hot, dt);
        if fading {
            self.touch(Dirty::PAINT | Dirty::TEXT);
        }
        fading
    }

    /// The reduced-motion policy for the style change of the rows.
    pub(crate) fn set_rows_reduced_motion(&mut self, reduced: bool) {
        self.rows.set_reduced_motion(reduced);
    }

    /// Texts of the menu and of its open submenus.
    fn paint_text(
        &self,
        rows: RowStyle<'_>,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        if !self.is_open {
            return;
        }
        let mm = self.mm();
        let eff_clip = clip.intersect(rect).intersect(self.bounds());
        let lead = mm.lead(&self.items);
        let open = self.submenu.as_ref().map(|(i, _)| *i);
        // The labels as the rows were measured, not wrapped again.
        let measured = self.row_heights();
        for (i, ((item, r), lines)) in self
            .items
            .iter()
            .zip(self.item_rects())
            .zip(measured.lines.iter())
            .enumerate()
        {
            let mix = rows.mix(theme, item, r.height, i, self.item_state(i, open));
            paint_item_text(
                item,
                r,
                lead,
                &mm,
                theme,
                eff_clip,
                self.rtl,
                Some(lines.as_slice()),
                &mix,
                text_commands,
            );
        }

        if let Some((_, sub)) = &self.submenu {
            sub.paint_text(rows.deeper(), sub.bounds(), clip, theme, text_commands);
        }
    }

    /// The style by state of this menu's rows, as the root of its submenus.
    fn row_style(&self) -> RowStyle<'_> {
        RowStyle {
            fade: &self.rows,
            local: &self.style,
            depth: 0,
        }
    }
}

impl Widget for Md3ContextMenu {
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
            && self.submenu.as_ref().is_none_or(|(_, sub)| sub.tick_idle())
            && self.rows_idle()
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.set_rows_reduced_motion(reduced);
    }

    /// Runs the safe-triangle delay of this level and of the open
    /// submenus; `true` while a switch waits.
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
        for child in self.children_mut() {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.set_label(Some(label));
        }
        use super::menu_cascade::TriangleTick;
        let waiting = match self.triangle.tick(dt) {
            TriangleTick::Idle => false,
            TriangleTick::Waiting => true,
            TriangleTick::Due(index) => {
                if self.is_open {
                    self.hover_item(Some(index));
                    self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
                }
                false
            }
        };
        let deeper = self.submenu.as_mut().is_some_and(|(_, sub)| sub.tick(dt));
        let fading = self.tick_rows(dt);
        if !waiting && !fading {
            self.retained.flags().settle_tick();
        }
        waiting || deeper || fading
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn requires_ordered_paint(&self) -> bool {
        self.glass && self.is_open
    }

    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        _overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        crate::widget_kit::glass_chrome::paint_menu_glass(
            self.glass,
            &self.surfaces,
            clip,
            theme,
            primitives,
            text,
            out,
        );
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if !self.is_open {
            return None;
        }
        let bounds = if rect.width > 0.0 && rect.height > 0.0 {
            rect
        } else {
            self.bounds()
        };
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Menu, bounds);
        node.label = self.label.clone();
        node.active_descendant = self.active_path().map(|p| self.node_ids.id(&p));
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, _rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut out = Vec::new();
        if self.is_open {
            let ids = &self.node_ids;
            self.push_tree_nodes(None, &mut Vec::new(), &mut |k| ids.id(k), &mut out);
        }
        out
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // Rebuilt by the app while open, with the same id: open again
        // where it was.
        let label = &self.label;
        if self
            .carry
            .layout(self.id, self.is_open, || label.clone().unwrap_or_default())
            && !self.is_open
        {
            match self.carry.take_adopted_point() {
                Some([x, y]) => self.show(x, y),
                None => {
                    self.is_open = true;
                    self.touch(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
                }
            }
        }
        self.set_ui_metrics(ctx.ui_metrics);
        let (rtl, glass) = (
            self.forced_rtl || ctx.is_rtl(),
            ctx.is_glass(md3_design::StyleSlot::Menu),
        );
        if (self.rtl, self.glass) != (rtl, glass) {
            self.touch(Dirty::PAINT | Dirty::TEXT);
        }
        self.rtl = rtl;
        self.glass = glass;
        if let Some(reduced) = engine.reduced_motion {
            self.set_rows_reduced_motion(reduced);
        }
        self.sync_rows(ctx);
        let bounds = self.bounds();
        // The node is a leaf of the menu's size: that size is the whole layout.
        let key_style = iron_engine_core::css::flexbox::FlexDivStyle::default()
            .with_width(iron_engine_core::css::values::CssValue::Dp(bounds.width))
            .with_height(iron_engine_core::css::values::CssValue::Dp(bounds.height));
        if let Some(node) = self.retained.recall(engine, ctx, &key_style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let style = iron_engine_core::layout::LayoutStyle {
            size: iron_engine_core::layout::Size {
                width: iron_engine_core::layout::Length::Points(bounds.width),
                height: iron_engine_core::layout::Length::Points(bounds.height),
            },
            ..Default::default()
        };
        let node = engine.new_leaf_node(style);
        self.retained
            .record(engine, start, node, ctx, &key_style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.paint(&self.style, self.row_style(), rect, clip, theme, instances);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.paint_text(self.row_style(), rect, clip, theme, text_commands);
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if !self.is_open {
            return EventResponse::Ignored;
        }
        // Hover, keyboard, scroll, press, submenu and selection are painted
        // state; the box only moves when the size does.
        let before = self.bounds();
        let response = self.handle_event_open(event, rect);
        let kinds = if self.bounds() == before {
            Dirty::PAINT | Dirty::TEXT
        } else {
            Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT
        };
        self.touch(kinds);
        response
    }
}

impl Md3ContextMenu {
    /// Lights item `index` (or none): opens its submenu, or closes the open
    /// one. `false` when it was already lit.
    fn hover_item(&mut self, index: Option<usize>) -> bool {
        if std::mem::replace(&mut self.hovered_index, index) == index {
            return false;
        }
        self.pressed = None;
        match index {
            Some(i) if self.items.get(i).is_some_and(|item| item.has_submenu()) => {
                self.open_submenu(i, false);
            }
            _ => self.submenu = None,
        }
        true
    }

    fn handle_event_open(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let bounds = self.bounds();
        let pos = LogicalPoint::new(event.client_x, event.client_y);

        let last = match event.kind {
            DomEventKind::PointerMove { .. } => self.triangle.moved((pos.x, pos.y)),
            _ => None,
        };
        // The deepest open submenu sees keys and the pointer over it first.
        if let Some(response) = self.route_to_submenu(event, rect) {
            if matches!(event.kind, DomEventKind::PointerMove { .. }) {
                // The pointer reached the submenu: no switch waits.
                self.triangle.cancel();
            }
            return response;
        }

        match event.kind {
            DomEventKind::Wheel { delta_y, .. } if delta_y.is_finite() => {
                self.scroll_offset = (self.scroll_offset - delta_y).clamp(0.0, self.max_scroll());
                self.hovered_index = None;
                EventResponse::Consumed
            }
            // Only a change of the highlighted item asks for a frame: a move
            // inside the same item (or across the padding with nothing lit)
            // is ignored, and leaving an item for the padding or the outside
            // clears its highlight and repaints.
            DomEventKind::PointerMove { .. } => {
                self.keyboard = false;
                let index = if bounds.contains_point(pos.x, pos.y) {
                    self.item_rects()
                        .position(|r| r.contains_point(pos.x, pos.y))
                        .filter(|&i| self.items.get(i).is_some_and(focusable))
                } else {
                    None
                };
                // With a submenu open, leaving the menu keeps its parent lit.
                if index.is_none() && self.submenu.is_some() {
                    self.triangle.cancel();
                    return EventResponse::Ignored;
                }
                // Moving toward the open submenu across a sibling
                // waits before switching (the cascade's safe triangle).
                if let (Some(i), Some((open, sub))) = (index, self.submenu.as_ref()) {
                    if *open != i && self.triangle.defer(last, (pos.x, pos.y), i, sub.bounds()) {
                        self.retained.mark(Dirty::TICK);
                        return EventResponse::Ignored;
                    }
                } else {
                    self.triangle.cancel();
                }
                if self.hover_item(index) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                self.pressed = None;
                if self.hovered_index.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }

            DomEventKind::PointerDown { .. } => {
                // Activation belongs to Click (completed down/up), never pointer down.
                if !self.contains_deep(pos.x, pos.y) {
                    self.dismiss();
                } else if bounds.contains_point(pos.x, pos.y) {
                    self.keyboard = false;
                    let pressed = self
                        .item_rects()
                        .position(|r| r.contains_point(pos.x, pos.y))
                        .filter(|&i| self.items.get(i).is_some_and(focusable));
                    self.pressed = pressed;
                }
                EventResponse::Consumed
            }
            DomEventKind::Click => {
                self.pressed = None;
                if bounds.contains_point(pos.x, pos.y) {
                    let index = self
                        .item_rects()
                        .position(|r| r.contains_point(pos.x, pos.y));
                    if let Some(i) = index {
                        if self.open_submenu(i, false) {
                            return EventResponse::Consumed;
                        }
                        if self.activate(i) {
                            return EventResponse::Consumed;
                        }
                    }
                    EventResponse::Consumed
                } else {
                    // A click outside closes the menu (light dismiss)
                    self.dismiss();
                    EventResponse::Consumed
                }
            }

            DomEventKind::KeyDown { .. } => self.key(event),
            DomEventKind::Blur | DomEventKind::PointerCancel => {
                self.dismiss();
                EventResponse::Handled
            }

            _ => EventResponse::Ignored,
        }
    }
}

/// Simple floating Material Design 3 tooltip.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3Tooltip {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    max_width: f32,
    /// Widget identifier.
    pub id: WidgetId,
    // Text, visibility and position are private and changed through
    // setters that mark (`set_text`, `show_at`, `hide`, `set_position`):
    // layout and paint are retained by marks alone (they were compared
    // through keys on every query of `layout_clean`).
    text: String,
    is_visible: bool,
    x: f32,
    y: f32,
    style: crate::widget_kit::style::StyleOverride,
    retained: Retained,
}

impl Md3Tooltip {
    style_override_builders!();

    /// Creates a tooltip with the given text.
    /// ```
    /// use iron_controls::menus::menu::Md3Tooltip;
    ///
    /// let tip = Md3Tooltip::new("Save changes");
    /// # let _ = tip;
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            metrics: Default::default(),
            max_width: f32::INFINITY,
            id: WidgetId::next(),
            text: text.into(),
            is_visible: false,
            x: 0.0,
            y: 0.0,
            style: crate::widget_kit::style::StyleOverride::NONE,
            retained: Retained::new(),
        }
    }

    with_id_builder!();

    /// Tooltip text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// A new text (lays the tooltip out again).
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text != text {
            self.text = text;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Whether the tooltip is visible.
    pub fn is_visible(&self) -> bool {
        self.is_visible
    }

    /// Position of the tooltip's top-left corner, `(x, y)`.
    pub fn position(&self) -> (f32, f32) {
        (self.x, self.y)
    }

    /// Moves the tooltip without showing or hiding it.
    pub fn set_position(&mut self, x: f32, y: f32) {
        if self.x.to_bits() != x.to_bits() || self.y.to_bits() != y.to_bits() {
            self.x = x;
            self.y = y;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Sets the UI metrics used in layout.
    pub fn set_ui_metrics(&mut self, metrics: iron_engine_core::core::metrics::UiMetrics) {
        if self.metrics != metrics {
            self.metrics = metrics;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }
    /// Sets the maximum width of the tooltip.
    pub fn with_max_width(mut self, width: f32) -> Self {
        if width.is_finite() {
            self.max_width = width.max(0.0);
        }
        self
    }
    fn lines(&self) -> Vec<String> {
        let style = self.metrics.type_style(TypeRole::BodySmall);
        iron_engine_core::text::layout::wrap_lines_weighted(
            &self.text,
            style.size,
            style.weight,
            (self.max_width - 16.0).max(1.0),
        )
    }
    /// Shows the tooltip at position (x, y).
    pub fn show_at(&mut self, x: f32, y: f32) {
        self.x = x;
        self.y = y;
        self.is_visible = true;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// A copy shown for the control at `anchor`: centered under it, 4 dp
    /// below, or above when there is no room below, kept inside `clip` and
    /// no wider than it. The placement of the buttons' tooltips
    /// (`Md3IconButton`, `Md3Button`).
    pub fn placed_for(&self, anchor: LayoutRect, clip: LayoutRect) -> Self {
        let mut tip = self.clone().with_max_width(clip.width);
        let b = tip.bounds();
        let x = (anchor.x + (anchor.width - b.width) * 0.5)
            .clamp(clip.x, (clip.x + clip.width - b.width).max(clip.x));
        let below = anchor.y + anchor.height + 4.0;
        let y = if below + b.height <= clip.y + clip.height {
            below
        } else {
            (anchor.y - 4.0 - b.height).max(clip.y)
        };
        tip.show_at(x, y);
        tip
    }

    /// Hides the tooltip.
    pub fn hide(&mut self) {
        self.is_visible = false;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Tooltip rectangle.
    pub fn bounds(&self) -> LayoutRect {
        let lines = self.lines();
        let style = self.metrics.type_style(TypeRole::BodySmall);
        let w = (lines
            .iter()
            .map(|line| {
                iron_engine_core::text::layout::TextLayout::shape_styled(line, &style).width
            })
            .fold(40.0, f32::max)
            + 16.0)
            .min(self.max_width);
        let h = self
            .metrics
            .row_height(self.metrics.components().tooltip.height, 16.0, 4.0)
            .max(lines.len() as f32 * style.line_height + 2.0 * self.metrics.padding(4.0));
        LayoutRect::new(self.x, self.y, w, h)
    }
}

impl Widget for Md3Tooltip {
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

    fn id(&self) -> WidgetId {
        self.id
    }

    /// A shown tooltip is a `Tooltip` node with its text (a hidden
    /// one is not in the tree). Anchors that own a tooltip also give its
    /// text as their description.
    fn accessibility_node(
        &self,
        _rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        self.is_visible.then(|| {
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::Tooltip,
                self.bounds(),
            )
            .with_label(self.text.clone())
        })
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.set_ui_metrics(ctx.ui_metrics);
        self.max_width = ctx.viewport_width.max(0.0);
        let b = self.bounds();
        // The node is a leaf of the tooltip's size: that size is the whole layout
        // (it follows the text and the maximum width).
        let key_style = iron_engine_core::css::flexbox::FlexDivStyle::default()
            .with_width(iron_engine_core::css::values::CssValue::Dp(b.width))
            .with_height(iron_engine_core::css::values::CssValue::Dp(b.height));
        if let Some(node) = self.retained.recall(engine, ctx, &key_style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let style = iron_engine_core::layout::LayoutStyle {
            size: iron_engine_core::layout::Size {
                width: iron_engine_core::layout::Length::Points(b.width),
                height: iron_engine_core::layout::Length::Points(b.height),
            },
            ..Default::default()
        };
        let node = engine.new_leaf_node(style);
        self.retained
            .record(engine, start, node, ctx, &key_style, 0)
    }

    fn render(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.is_visible {
            return;
        }

        let b = self.bounds();

        let r = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Tooltip,
            &self.style,
            b.height,
        );
        instances.push(crate::widget_kit::style::paint_surface(
            theme, &r, b, clip, 1.0,
        ));
    }

    fn render_text(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        if !self.is_visible {
            return;
        }

        let b = self.bounds();

        let lines = self.lines();
        let style = self.metrics.type_style(TypeRole::BodySmall);
        let line_height = style.line_height;
        let top = b.y + (b.height - lines.len() as f32 * line_height) * 0.5;
        for (index, line) in lines.into_iter().enumerate() {
            text_commands.push(TextDrawCommand::styled(
                line,
                b.x + 8.0,
                top + (index as f32 + 0.5) * line_height + baseline_offset(style.size),
                &style,
                crate::widget_kit::style::resolve(
                    theme,
                    md3_design::app_style::StyleSlot::Tooltip,
                    &self.style,
                    b.height,
                )
                .on_fill
                .to_linear_f32_rgba(),
                clip.intersect(b).to_array(),
            ));
        }
    }
}

#[cfg(test)]
mod measure_tests {
    use super::*;
    use iron_engine_core::core::metrics::{UiDensity, UiMetrics};
    use iron_engine_core::text::layout::TextLayout;

    /// An item with supporting text: a taller row, the second line under
    /// the label in body-small, and the text as the item's description.
    /// The other rows stay as they were.
    #[test]
    fn supporting_text_adds_a_second_line_under_the_label() -> Result<(), String> {
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0)
            .map_err(|e| format!("{e:?}"))?;
        let mut menu = Md3ContextMenu::new(vec![
            Md3MenuItem::new("copy", "Copy"),
            Md3MenuItem::new("export", "Export")
                .with_supporting_text("Saves a copy as PDF")
                .with_shortcut("Ctrl+E"),
        ]);
        let plain = Md3ContextMenu::new(vec![Md3MenuItem::new("copy", "Copy")]);
        let viewport = LayoutRect::new(0.0, 0.0, 1280.0, 900.0);
        let at = LayoutRect::new(10.0, 10.0, 0.0, 0.0);
        menu.place_in(at, viewport);
        menu.show(menu.x(), menu.y());
        let mut alone = plain.clone();
        alone.place_in(at, viewport);
        alone.show(alone.x(), alone.y());
        let (copy, export) = (menu.item_rect(0), menu.item_rect(1));
        assert_eq!(
            copy.height,
            alone.item_rect(0).height,
            "a plain row is unchanged"
        );
        assert!(export.height > copy.height, "{export:?} vs {copy:?}");
        // Wide enough for the supporting line: the label does not wrap.
        assert!(menu.width() >= alone.width());

        let theme = ThemeManager::default();
        let mut text = Vec::new();
        menu.render_text(menu.bounds(), viewport, &theme, &mut text);
        let find = |t: &str| {
            text.iter().find(|c| c.text.as_str() == t).ok_or(format!(
                "{t:?} not drawn in {:?}",
                text.iter().map(|c| c.text.as_str()).collect::<Vec<_>>()
            ))
        };
        let (label, support) = (find("Export")?, find("Saves a copy as PDF")?);
        assert!(support.baseline_y > label.baseline_y, "under the label");
        assert!(
            support.size_pt < label.size_pt || support.size_pt <= 12,
            "smaller type"
        );
        assert_eq!(support.x, label.x, "aligned with the label");
        for c in [label, support] {
            assert!(
                c.baseline_y > export.y && c.baseline_y < export.y + export.height,
                "inside the row: {} at {}",
                c.text,
                c.baseline_y
            );
        }

        let nodes = menu.virtual_accessibility_nodes(menu.bounds());
        let node = nodes
            .iter()
            .find(|n| n.label.as_deref() == Some("Export"))
            .ok_or("export node")?;
        assert_eq!(node.description.as_deref(), Some("Saves a copy as PDF"));
        let copy_node = nodes
            .iter()
            .find(|n| n.label.as_deref() == Some("Copy"))
            .ok_or("copy node")?;
        assert_eq!(copy_node.description, None);

        // The cascading menus (menu bar, tiered) size their rows the same way.
        let mm = super::super::menu_cascade::MenuMetrics::new(UiMetrics::default());
        let item = Md3MenuItem::new("export", "Export").with_supporting_text("Saves a copy");
        assert!(mm.row(&item) > mm.row(&Md3MenuItem::new("copy", "Copy")));
        Ok(())
    }

    /// What a menu draws and where its rows are, for comparing two menus.
    fn drawn(menu: &Md3ContextMenu) -> String {
        let theme = ThemeManager::default();
        let viewport = LayoutRect::new(0.0, 0.0, 1280.0, 900.0);
        let (mut prims, mut text) = (Vec::new(), Vec::new());
        menu.render(menu.bounds(), viewport, &theme, &mut prims);
        menu.render_text(menu.bounds(), viewport, &theme, &mut text);
        let rects: Vec<LayoutRect> = menu.item_rects().collect();
        format!(
            "{:?} {:?} {:?} {:?} {} {:?} {:?}",
            menu.bounds(),
            rects,
            menu.item_rect(3),
            menu.scrollbar_thumb(),
            menu.max_scroll(),
            prims,
            text
        )
    }

    /// The same menu with nothing measured yet.
    #[cfg_attr(feature = "inspector", track_caller)]
    fn from_scratch(menu: &Md3ContextMenu) -> Md3ContextMenu {
        let mut fresh = menu.clone();
        fresh.measured = MenuMeasure::default();
        fresh
    }

    /// The measured rows (heights, wrapped lines, natural width)
    /// follow every input: new items through the setter and through the
    /// field itself, a label edited in place, another width, other metrics
    /// and a placement in another viewport. After each change the menu
    /// draws exactly what a menu measured from scratch draws.
    #[test]
    fn measured_rows_follow_items_width_and_metrics() -> Result<(), String> {
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0)
            .map_err(|e| format!("{e:?}"))?;
        let items = |n: usize, long: bool| -> Vec<Md3MenuItem> {
            (0..n)
                .map(|i| {
                    let label = if long && i % 3 == 0 {
                        format!("Action {i} with a long label that wraps onto several lines")
                    } else {
                        format!("Action {i}")
                    };
                    let item = Md3MenuItem::new(format!("i{i}"), label).with_shortcut("Ctrl+K");
                    if i == 4 {
                        Md3MenuItem::separator()
                    } else {
                        item
                    }
                })
                .collect()
        };
        let mut menu = Md3ContextMenu::new(items(12, false));
        menu.show(20.0, 20.0);
        let wide = LayoutRect::new(0.0, 0.0, 1280.0, 900.0);
        menu.place_in(LayoutRect::new(20.0, 20.0, 0.0, 0.0), wide);
        let check = |menu: &Md3ContextMenu, step: &str| {
            assert_eq!(drawn(menu), drawn(&from_scratch(menu)), "{step}");
        };
        check(&menu, "first");
        check(&menu, "again, measured");
        menu.set_items(items(12, true));
        menu.place_in(LayoutRect::new(20.0, 20.0, 0.0, 0.0), wide);
        check(&menu, "long labels");
        assert!(
            menu.item_rect(0).height > menu.item_rect(1).height,
            "a long label wraps and grows its row"
        );
        menu.items = items(20, true);
        check(&menu, "items written to the field");
        if let Some(item) = menu.items.get_mut(1) {
            item.label = "Label replaced in place, much longer than the previous one".into();
        }
        check(&menu, "a label edited in place");
        if let Some(item) = menu.items.get_mut(2) {
            item.trailing_icon = Some("star".into());
            item.leading_icon = Some("edit".into());
        }
        check(&menu, "icons");
        menu.set_width(160.0);
        check(&menu, "narrower");
        menu.width = 300.0;
        check(&menu, "width written to the field");
        let metrics = UiMetrics::new(1.5, UiDensity::Comfortable).map_err(|e| format!("{e:?}"))?;
        menu.set_ui_metrics(metrics);
        check(&menu, "other metrics");
        menu.place_in(
            LayoutRect::new(20.0, 20.0, 0.0, 0.0),
            LayoutRect::new(0.0, 0.0, 220.0, 300.0),
        );
        check(&menu, "placed in a small viewport");
        Ok(())
    }
}
