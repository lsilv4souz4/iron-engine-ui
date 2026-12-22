//! # Generic toolbar
//!
//! `Md3Toolbar` is the Material 3 Expressive docked toolbar:
//! `surface_container` container at full width, 64 dp tall
//! (`ComponentMetrics::toolbar`), items in three bands (start, center and end).
//! Items: text button, icon button, toggle, separator and
//! groups (contiguous items with a common background, `surface_container_high`).
//!
//! Overflow: items are measured (icon 48 dp; text `LabelLarge` + 24 dp;
//! separator 1 dp; 4 dp between items, 8 dp of padding). When they do not fit,
//! the suffix that does not fit goes to an `Md3MenuButton` menu opened by the
//! "More options" button (`more_vert`), which is always visible on overflow; the
//! selection in the menu activates the item (a toggle flips).
//!
//! Keyboard per the APG "toolbar": one Tab stop; horizontal `RovingFocus`
//! (Left/Right with wraparound, Home/End) among the visible items and the
//! overflow button, skipping separators and disabled items; Enter/Space activate; on the
//! overflow button Enter/Space/Down open the menu and, once open, the menu receives
//! the keys (Escape closes). `Toolbar` role with an active descendant; items are
//! `Button` (`toggled` on the toggles).

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleNode, AccessibleOrientation,
};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::actions::ButtonVariant;
use super::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    styled_label_command, styled_text_width, InteractionFlags, KEY_DOWN, KEY_UP,
};
use super::menu::Md3MenuItem;
use super::menu_button::Md3MenuButton;
use super::rtl_support::{mirror_rect, mirror_rects};
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, VariantMode};

/// Band of an item in the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum ToolbarSlot {
    #[default]
    /// Item aligned to the start of the bar.
    Start,
    /// Item centered in the bar.
    Center,
    /// Item aligned to the end of the bar.
    End,
}

/// Type of a toolbar item.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolbarItemKind {
    /// Text button.
    Button,
    /// Icon button (the label is the accessible name).
    Icon(&'static str),
    /// Toggle icon button with the current state.
    Toggle(&'static str, bool),
    /// Visual separator (not focusable, never goes to the menu).
    Separator,
}

/// What a toolbar icon string resolved to.
///
/// [`ToolbarItem::icon`] and [`ToolbarItem::toggle`] take either an SVG path
/// (`Md3IconPaths::*`, drawn from the icon atlas) or the name of a Material
/// Symbol (`"undo"`, `"format_bold"`, drawn with the symbol font). A string
/// that is neither, or a symbol name while no symbol font is available, is
/// `Missing`: the bar draws a visible marker in the item and, in debug
/// builds, prints one warning per name. It is the rule every icon string
/// of the library follows
/// ([`IconSource`](iron_controls::widget_kit::icon_lookup::IconSource)).
pub type ToolbarIcon = iron_controls::widget_kit::icon_lookup::IconSource;

/// Resolves an icon string: SVG path first, then the Material Symbols
/// catalog by name.
pub fn resolve_toolbar_icon(icon: &'static str) -> ToolbarIcon {
    iron_controls::widget_kit::icon_lookup::resolve_icon(
        "Md3Toolbar",
        icon,
        "the item shows a marker",
    )
}

/// Toolbar item.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarItem {
    /// Item label.
    pub label: String,
    /// Item type (button, icon, toggle or separator).
    pub kind: ToolbarItemKind,
    /// Tells whether the item is disabled.
    pub disabled: bool,
}

impl ToolbarItem {
    /// Creates a button with the given label.
    pub fn button(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            kind: ToolbarItemKind::Button,
            disabled: false,
        }
    }

    /// Creates a button with an icon and a label. `icon` is an SVG path
    /// (`Md3IconPaths::*`) or a Material Symbol name (`"undo"`); see
    /// [`ToolbarIcon`].
    pub fn icon(icon: &'static str, label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            kind: ToolbarItemKind::Icon(icon),
            disabled: false,
        }
    }

    /// Creates a toggle button with an icon (path or symbol name, see
    /// [`ToolbarIcon`]), a label and an initial state.
    pub fn toggle(icon: &'static str, label: impl Into<String>, on: bool) -> Self {
        Self {
            label: label.into(),
            kind: ToolbarItemKind::Toggle(icon, on),
            disabled: false,
        }
    }

    /// Creates a visual separator between items.
    pub fn separator() -> Self {
        Self {
            label: String::new(),
            kind: ToolbarItemKind::Separator,
            disabled: false,
        }
    }

    with_disabled_builder!(
        /// Sets whether the item is disabled (builder).
        field disabled
    );

    /// Tells whether the item is a separator.
    pub fn is_separator(&self) -> bool {
        self.kind == ToolbarItemKind::Separator
    }

    /// Toggle state; `None` for the other types.
    pub fn toggled(&self) -> Option<bool> {
        match self.kind {
            ToolbarItemKind::Toggle(_, on) => Some(on),
            _ => None,
        }
    }

    /// What the item's icon string resolves to; `None` for text
    /// buttons and separators.
    pub fn resolved_icon(&self) -> Option<ToolbarIcon> {
        match self.kind {
            ToolbarItemKind::Icon(icon) | ToolbarItemKind::Toggle(icon, _) => {
                Some(resolve_toolbar_icon(icon))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    item: ToolbarItem,
    slot: ToolbarSlot,
    group: Option<usize>,
    id: WidgetId,
}

/// Toolbar geometry for a rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarArrangement {
    /// How many items (a prefix in flat order) stay in the bar.
    pub visible: usize,
    /// Rectangles of the visible items.
    pub rects: Vec<LayoutRect>,
    /// Overflow button, when there is overflow.
    pub overflow: Option<LayoutRect>,
}

type ActionCallback = Rc<dyn Fn(usize)>;
type ToggleCallback = Rc<dyn Fn(usize, bool)>;

/// Docked toolbar with overflow into a menu.
pub struct Md3Toolbar {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    metrics: UiMetrics,
    id: WidgetId,
    name: String,
    overflow_label: String,
    /// `true` while the overflow label is the locale default.
    overflow_default: bool,
    entries: Vec<Entry>,
    groups: Vec<String>,
    disabled: bool,
    /// Focused flat index; `entries.len()` is the overflow button.
    focus: usize,
    focused: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    /// Text direction of the last layout: mirrors Left/Right.
    rtl: bool,
    menu: Md3MenuButton,
    /// Items (flat indices) and states that the current menu shows.
    menu_items: Vec<(usize, Option<bool>, bool)>,
    selection: Rc<RefCell<Option<String>>>,
    last_rect: Cell<LayoutRect>,
    on_action: Option<ActionCallback>,
    on_toggle: Option<ToggleCallback>,
    /// Per-instance changes over the theme's `ToolbarItem` slot.
    style: StyleOverride,
    /// Style of the interaction state of each item, by position in the bar
    /// (the overflow button comes after the visible items); the fade follows
    /// the item under the pointer or the keyboard.
    fade: ItemFade<usize>,
    /// Retained layout (the height is the only layout datum of the bar).
    retained: Retained,
}

impl std::fmt::Debug for Md3Toolbar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Toolbar")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("items", &self.entries.len())
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

impl Md3Toolbar {
    /// `name` is the accessible name of the bar.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>) -> Self {
        let selection = Rc::new(RefCell::new(None));
        let overflow_label = UiStrings::of(Locale::default()).more_options.to_string();
        Self {
            motion_seen: Default::default(),
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            name: name.into(),
            menu: Self::build_menu(&overflow_label, Vec::new(), &selection),
            overflow_label,
            overflow_default: true,
            entries: Vec::new(),
            groups: Vec::new(),
            disabled: false,
            focus: 0,
            focused: false,
            hovered: None,
            pressed: None,
            rtl: false,
            menu_items: Vec::new(),
            selection,
            last_rect: Cell::new(LayoutRect::default()),
            on_action: None,
            on_toggle: None,
            style: StyleOverride::NONE,
            fade: ItemFade::default(),
            retained: Retained::new(),
        }
    }

    with_id_builder!();
    iron_controls::style_override_builders!();

    /// Whether the position `slot` of the bar is disabled and whether it is
    /// selected: a toggle that is on, or the overflow button with its menu
    /// open.
    fn slot_mode(&self, a: &ToolbarArrangement, slot: usize) -> (bool, bool) {
        if slot >= a.visible {
            return (self.disabled, self.menu.is_open());
        }
        let on = self
            .entries
            .get(slot)
            .is_some_and(|e| matches!(e.item.kind, ToolbarItemKind::Toggle(_, true)));
        (!self.item_enabled(slot), on)
    }

    /// The interaction state of the position `slot` of the bar.
    fn slot_state(&self, a: &ToolbarArrangement, slot: usize) -> InteractionState {
        let (disabled, selected) = self.slot_mode(a, slot);
        self.flags(slot, self.roving_slot(a))
            .interaction(disabled, InteractionState::REST.selected(selected))
    }

    /// The position the pointer or the keyboard is on, with its state, in
    /// the geometry of the last paint.
    fn hot_slot(&self) -> Option<(usize, InteractionState)> {
        if self.disabled {
            return None;
        }
        let focus = self.focused && iron_engine_core::core::interaction::focus_visible();
        let pointer = self.pressed.or(self.hovered);
        if pointer.is_none() && !focus {
            // Nothing is hot: the bar is not arranged.
            return None;
        }
        let a = self.arrange(self.last_rect.get());
        let slot = pointer.unwrap_or_else(|| self.roving_slot(&a));
        let (disabled, _) = self.slot_mode(&a, slot);
        (!disabled).then(|| (slot, self.slot_state(&a, slot)))
    }

    /// What the position `slot` paints in a box `height` dp tall: its own
    /// `fill` and `content`, with the theme's `ToolbarItem` slot, the
    /// instance style and the style of its interaction state on top.
    fn slot_look(
        &self,
        theme: &ThemeManager,
        a: &ToolbarArrangement,
        slot: usize,
        height: f32,
        fill: Argb,
        content: Argb,
    ) -> (OwnLook, StateMix) {
        let kind = StyleSlot::ToolbarItem;
        let mix = self.fade.mix(theme, kind, &self.style, height, slot, || {
            self.slot_state(a, slot)
        });
        let own = OwnLook {
            fill,
            border: None,
            elevation: md3_design::tokens::Elevation::Level0,
            radii: [height * 0.5; 4],
            content,
        };
        let (disabled, selected) = self.slot_mode(a, slot);
        let mode = VariantMode::of(disabled, selected);
        (
            own.styled(theme, kind, &self.style, mode, height, &mix),
            mix,
        )
    }

    fn insert(&mut self, slot: ToolbarSlot, item: ToolbarItem, group: Option<usize>) {
        let at = self
            .entries
            .iter()
            .position(|e| e.slot > slot)
            .unwrap_or(self.entries.len());
        self.entries.insert(
            at,
            Entry {
                item,
                slot,
                group,
                id: WidgetId::next(),
            },
        );
        self.focus = self.first_enabled().unwrap_or(0);
        self.retained.mark(Dirty::ALL);
    }

    /// Appends an item to the end of band `slot`.
    pub fn with_item(mut self, slot: ToolbarSlot, item: ToolbarItem) -> Self {
        self.insert(slot, item, None);
        self
    }

    /// Sets the items of a bar slot (builder).
    pub fn with_items(mut self, slot: ToolbarSlot, items: Vec<ToolbarItem>) -> Self {
        for item in items {
            self.insert(slot, item, None);
        }
        self
    }

    /// Named group of contiguous items (common background; the name becomes the accessible
    /// description of each item).
    pub fn with_group(
        mut self,
        slot: ToolbarSlot,
        name: impl Into<String>,
        items: Vec<ToolbarItem>,
    ) -> Self {
        let g = self.groups.len();
        self.groups.push(name.into());
        for item in items {
            self.insert(slot, item, Some(g));
        }
        self
    }

    /// Accessible name of the overflow button (default "More options", localized).
    pub fn with_overflow_label(mut self, label: impl Into<String>) -> Self {
        self.overflow_label = label.into();
        self.overflow_default = false;
        self.menu_items.clear();
        self.menu = Self::build_menu(&self.overflow_label, Vec::new(), &self.selection);
        self.retained.mark(Dirty::ALL);
        self
    }

    with_disabled_builder!(
        /// Sets whether the whole bar is disabled (builder).
        field disabled, mark Dirty::PAINT
    );

    /// `on_action(i)` for buttons (flat index, start-center-end order).
    pub fn with_on_action(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_action = Some(Rc::new(callback));
        self
    }

    /// `on_toggle(i, on)` for toggles.
    pub fn with_on_toggle(mut self, callback: impl Fn(usize, bool) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(callback));
        self
    }

    /// Items of all slots, in order.
    pub fn items(&self) -> Vec<&ToolbarItem> {
        self.entries.iter().map(|e| &e.item).collect()
    }

    /// Widget ids of each item.
    pub fn item_ids(&self) -> Vec<WidgetId> {
        self.entries.iter().map(|e| e.id).collect()
    }

    /// Semantic id of the overflow button.
    pub fn overflow_id(&self) -> WidgetId {
        self.menu.id()
    }

    /// Focused flat index; `items().len()` is the overflow button.
    pub fn focus_index(&self) -> usize {
        self.focus
    }

    /// Tells whether the overflow menu is open.
    pub fn is_overflow_open(&self) -> bool {
        self.menu.is_open()
    }

    /// Changes the state of a toggle, without a callback.
    pub fn set_toggled(&mut self, index: usize, on: bool) {
        if let Some(e) = self.entries.get_mut(index) {
            if let ToolbarItemKind::Toggle(icon, _) = e.item.kind {
                e.item.kind = ToolbarItemKind::Toggle(icon, on);
                self.retained.mark(Dirty::PAINT);
            }
        }
    }

    fn build_menu(
        label: &str,
        items: Vec<Md3MenuItem>,
        selection: &Rc<RefCell<Option<String>>>,
    ) -> Md3MenuButton {
        let sink = selection.clone();
        Md3MenuButton::new(label, items)
            .with_variant(ButtonVariant::Text)
            .with_on_selected(move |id| {
                iron_engine_core::core::reentrancy::with_mut(&sink, "toolbar.selected", |s| {
                    *s = Some(id.to_string());
                });
            })
    }

    fn touch(&self) -> f32 {
        self.metrics.components().touch_target
    }

    fn sizes(&self) -> md3_design::ToolbarMetrics {
        self.metrics.components().toolbar
    }

    fn item_width(&self, item: &ToolbarItem) -> f32 {
        match item.kind {
            ToolbarItemKind::Separator => self.metrics.components().toolbar_item.separator_width,
            ToolbarItemKind::Icon(_) | ToolbarItemKind::Toggle(..) => self.touch(),
            ToolbarItemKind::Button => {
                let label = self.metrics.type_style(TypeRole::LabelLarge);
                (styled_text_width(&item.label, &label)
                    + 2.0 * self.metrics.components().toolbar_item.text_padding)
                    .max(self.touch())
            }
        }
    }

    /// Measures and distributes the items in `rect`. In RTL the start slot
    /// is on the right and the overflow button on the left (hit
    /// testing, paint and accessibility all read this arrangement).
    pub fn arrange(&self, rect: LayoutRect) -> ToolbarArrangement {
        let mut a = self.arrange_ltr(rect);
        mirror_rects(&mut a.rects, rect, self.rtl);
        a.overflow = a.overflow.map(|r| mirror_rect(r, rect, self.rtl));
        a
    }

    /// [`arrange`](Self::arrange) laid out from the left.
    fn arrange_ltr(&self, rect: LayoutRect) -> ToolbarArrangement {
        let s = self.sizes();
        let touch = self.touch();
        let widths: Vec<f32> = self
            .entries
            .iter()
            .map(|e| self.item_width(&e.item))
            .collect();
        let n = widths.len();
        let row = |w: &[f32]| -> f32 {
            w.iter().sum::<f32>() + (w.len().saturating_sub(1)) as f32 * s.item_space
        };
        let item_rect = |x: f32, w: f32, sep: bool| {
            let h = if sep { touch * 0.5 } else { touch };
            LayoutRect::new(x, rect.y + (rect.height - h) * 0.5, w, h)
        };
        let full = 2.0 * s.padding + row(&widths);
        if full <= rect.width + 0.01 {
            // Everything fits: start on the left, end on the right, center centered.
            let range = |slot: ToolbarSlot| -> (usize, usize) {
                let a = self
                    .entries
                    .iter()
                    .position(|e| e.slot == slot)
                    .unwrap_or(n);
                let b = self
                    .entries
                    .iter()
                    .rposition(|e| e.slot == slot)
                    .map_or(a, |i| i + 1);
                (a, b.max(a))
            };
            let (s0, s1) = range(ToolbarSlot::Start);
            let (c0, c1) = range(ToolbarSlot::Center);
            let (e0, e1) = range(ToolbarSlot::End);
            let start_x = rect.x + s.padding;
            let start_end = start_x + row(widths.get(s0..s1).unwrap_or_default());
            let end_w = row(widths.get(e0..e1).unwrap_or_default());
            let end_x = rect.x + rect.width - s.padding - end_w;
            let center_w = row(widths.get(c0..c1).unwrap_or_default());
            let gap_before = if s1 > s0 { s.item_space } else { 0.0 };
            let gap_after = if e1 > e0 { s.item_space } else { 0.0 };
            let lo = start_end + gap_before;
            let hi = (end_x - gap_after - center_w).max(lo);
            let center_x = (rect.x + (rect.width - center_w) * 0.5).clamp(lo, hi);
            let mut rects = Vec::with_capacity(n);
            for (slot_start, (a, b)) in
                [(start_x, (s0, s1)), (center_x, (c0, c1)), (end_x, (e0, e1))]
            {
                let mut x = slot_start;
                let slot_widths = widths.get(a..b).unwrap_or_default();
                let slot_entries = self.entries.get(a..b).unwrap_or_default();
                for (w, e) in slot_widths.iter().zip(slot_entries) {
                    rects.push(item_rect(x, *w, e.item.is_separator()));
                    x += w + s.item_space;
                }
            }
            return ToolbarArrangement {
                visible: n,
                rects,
                overflow: None,
            };
        }
        // Overflow: the longest prefix that fits together with the "more" button.
        let budget = rect.width - 2.0 * s.padding - touch;
        let mut used = 0.0;
        let mut visible = 0;
        for w in &widths {
            if used + w + s.item_space > budget + 0.01 {
                break;
            }
            used += w + s.item_space;
            visible += 1;
        }
        while visible > 0
            && self
                .entries
                .get(visible - 1)
                .is_some_and(|e| e.item.is_separator())
        {
            visible -= 1;
        }
        let mut rects = Vec::with_capacity(visible);
        let mut x = rect.x + s.padding;
        for (i, w) in widths.iter().enumerate().take(visible) {
            let separator = self.entries.get(i).is_some_and(|e| e.item.is_separator());
            rects.push(item_rect(x, *w, separator));
            x += w + s.item_space;
        }
        let overflow = item_rect(rect.x + rect.width - s.padding - touch, touch, false);
        ToolbarArrangement {
            visible,
            rects,
            overflow: Some(overflow),
        }
    }

    /// Flat indices of the items that go to the overflow menu at `width`.
    pub fn overflow_items(&self, width: f32) -> Vec<usize> {
        let a = self.arrange(LayoutRect::new(0.0, 0.0, width, self.height()));
        if a.overflow.is_none() {
            return Vec::new();
        }
        (a.visible..self.entries.len())
            .filter(|i| self.entries.get(*i).is_some_and(|e| !e.item.is_separator()))
            .collect()
    }

    fn height(&self) -> f32 {
        self.sizes()
            .height
            .max(self.touch() + 2.0 * self.sizes().padding)
    }

    fn item_enabled(&self, i: usize) -> bool {
        !self.disabled
            && self
                .entries
                .get(i)
                .is_some_and(|e| !e.item.disabled && !e.item.is_separator())
    }

    fn first_enabled(&self) -> Option<usize> {
        (0..self.entries.len()).find(|i| self.item_enabled(*i))
    }

    /// Roving position (0..visible = items, visible = overflow).
    fn roving_slot(&self, a: &ToolbarArrangement) -> usize {
        if self.focus >= a.visible && a.overflow.is_some() {
            a.visible
        } else {
            self.focus.min(a.visible.saturating_sub(1))
        }
    }

    fn slot_to_focus(&self, a: &ToolbarArrangement, slot: usize) -> usize {
        if slot >= a.visible {
            self.entries.len()
        } else {
            slot
        }
    }

    fn sync_menu(&mut self, a: &ToolbarArrangement) {
        if self.menu.is_open() {
            return;
        }
        let wanted: Vec<(usize, Option<bool>, bool)> = if a.overflow.is_some() {
            (a.visible..self.entries.len())
                .filter_map(|i| self.entries.get(i).map(|e| (i, e)))
                .filter(|(_, e)| !e.item.is_separator())
                .map(|(i, e)| (i, e.item.toggled(), e.item.disabled))
                .collect()
        } else {
            Vec::new()
        };
        if wanted == self.menu_items {
            return;
        }
        let items = wanted
            .iter()
            .filter_map(|(i, on, disabled)| {
                let it = &self.entries.get(*i)?.item;
                let mut m = Md3MenuItem::new(i.to_string(), it.label.clone());
                if *on == Some(true) {
                    m = m.with_shortcut("✓");
                }
                m.is_disabled = *disabled || self.disabled;
                Some(m)
            })
            .collect();
        self.menu = Self::build_menu(&self.overflow_label, items, &self.selection);
        self.menu_items = wanted;
    }

    fn activate(&mut self, i: usize) -> EventResponse {
        if !self.item_enabled(i) {
            return EventResponse::Ignored;
        }
        self.focus = i;
        let Some(kind) = self.entries.get(i).map(|e| e.item.kind.clone()) else {
            return EventResponse::Ignored;
        };
        match kind {
            ToolbarItemKind::Toggle(icon, on) => {
                if let Some(entry) = self.entries.get_mut(i) {
                    entry.item.kind = ToolbarItemKind::Toggle(icon, !on);
                }
                if let Some(cb) = &self.on_toggle {
                    cb(i, !on);
                }
            }
            ToolbarItemKind::Separator => return EventResponse::Ignored,
            _ => {
                if let Some(cb) = &self.on_action {
                    cb(i);
                }
            }
        }
        EventResponse::Consumed
    }

    /// Forwards to the overflow menu and applies the selection made in it.
    fn forward_to_menu(&mut self, event: &DomEvent, anchor: LayoutRect) -> EventResponse {
        let response = self.menu.handle_event(event, anchor);
        let picked = self.selection.borrow_mut().take();
        if let Some(i) = picked.and_then(|id| id.parse::<usize>().ok()) {
            self.activate(i);
            self.focus = self.entries.len();
            return EventResponse::Consumed;
        }
        response
    }

    fn hit(&self, a: &ToolbarArrangement, x: f32, y: f32) -> Option<usize> {
        a.rects
            .iter()
            .position(|r| r.contains_point(x, y))
            .filter(|i| self.item_enabled(*i))
    }

    fn item_colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        i: usize,
    ) -> (Argb, Argb) {
        let Some(e) = self.entries.get(i) else {
            return (Argb::TRANSPARENT, s.on_surface_variant);
        };
        if self.disabled || e.item.disabled {
            return (
                Argb::TRANSPARENT,
                disabled_content_with(s.on_surface, levels),
            );
        }
        match e.item.kind {
            ToolbarItemKind::Toggle(_, true) => (s.secondary_container, s.on_secondary_container),
            ToolbarItemKind::Button => (Argb::TRANSPARENT, s.primary),
            ToolbarItemKind::Separator => (Argb::TRANSPARENT, s.outline_variant),
            _ => (Argb::TRANSPARENT, s.on_surface_variant),
        }
    }

    fn flags(&self, slot: usize, focus_slot: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(slot),
            pressed: self.pressed == Some(slot),
            focused: self.focused && focus_slot == slot,
        }
    }
}

impl Widget for Md3Toolbar {
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }

    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.rtl = ctx.is_rtl();
        if self.fade.sync(StyleSlot::ToolbarItem, &self.style, ctx) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if self.overflow_default && self.overflow_label != ctx.strings().more_options {
            self.overflow_label = ctx.strings().more_options.to_owned();
            self.menu_items.clear();
            self.menu = Self::build_menu(&self.overflow_label, Vec::new(), &self.selection);
            self.retained.mark(Dirty::ALL);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(self.height()));
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        // The menu only needs the metrics (its node stays out of the tree).
        let _ = self.menu.laid_out(engine, ctx);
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
        self.last_rect.set(rect);
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        out.push(shape(rect, clip, [0.0; 4], s.surface_container, none, 0.0));
        let a = self.arrange(rect);
        let inner = clip.intersect(rect);
        // Background of the groups (contiguous items of the same group).
        let mut i = 0;
        while i < a.visible {
            if let Some(g) = self.entries.get(i).and_then(|e| e.group) {
                let mut j = i;
                while j + 1 < a.visible
                    && self.entries.get(j + 1).is_some_and(|e| e.group == Some(g))
                {
                    j += 1;
                }
                let (Some(&r0), Some(&r1)) = (a.rects.get(i), a.rects.get(j)) else {
                    break;
                };
                let pad = self.sizes().item_space;
                // In RTL the first item of the group is the rightmost.
                let left = r0.x.min(r1.x);
                let right = (r1.x + r1.width).max(r0.x + r0.width);
                let r = LayoutRect::new(
                    left - pad,
                    r0.y - pad,
                    right - left + 2.0 * pad,
                    r0.height + 2.0 * pad,
                );
                out.push(shape(
                    r,
                    inner,
                    [r.height * 0.5; 4],
                    s.surface_container_high,
                    none,
                    0.0,
                ));
                i = j + 1;
            } else {
                i += 1;
            }
        }
        let focus_slot = self.roving_slot(&a);
        for (i, r) in a.rects.iter().enumerate() {
            let (fill, content) = self.item_colors(s, &theme.state_layers(), i);
            if self.entries.get(i).is_some_and(|e| e.item.is_separator()) {
                let line = LayoutRect::new(
                    r.x,
                    r.y,
                    self.metrics.components().toolbar_item.separator_width,
                    r.height,
                );
                out.push(shape(line, inner, [0.0; 4], content, none, 0.0));
                continue;
            }
            let (look, mix) = self.slot_look(theme, &a, i, r.height, fill, content);
            let radius = look.radii;
            let (border, border_width) = look.border.unwrap_or((none, 0.0));
            if look.fill.a() > 0 || border_width > 0.0 {
                let mut p = shape(*r, inner, radius, look.fill, border, border_width);
                if look.elevation != md3_design::tokens::Elevation::Level0 {
                    p = p.with_elevation(look.elevation);
                }
                out.push(p);
            }
            let opacity = mix.layer_opacity(
                self.flags(i, focus_slot)
                    .opacity_with(!self.item_enabled(i), &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(*r, inner, radius, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(look.content), opacity);
                out.push(p);
            }
            // Focus-visible.
            if self.focused
                && focus_slot == i
                && iron_engine_core::core::interaction::focus_visible()
            {
                out.push(shape(
                    r.inset(-2.0, -2.0),
                    clip,
                    [r.height * 0.5 + 2.0; 4],
                    none,
                    s.secondary,
                    2.0,
                ));
            }
            // An icon that resolved to nothing gets a visible marker
            // (outlined square in the error color; the "?" is drawn with the text).
            if self.entries.get(i).and_then(|e| e.item.resolved_icon())
                == Some(ToolbarIcon::Missing)
            {
                let size = self.sizes().icon_size;
                let b = centered(*r, size, size);
                out.push(shape(b, inner, [4.0; 4], none, s.error, 2.0));
            }
        }
        if let Some(r) = a.overflow {
            let slot = a.visible;
            let fill = if self.menu.is_open() {
                s.secondary_container
            } else {
                none
            };
            let (look, mix) = self.slot_look(theme, &a, slot, r.height, fill, s.on_surface_variant);
            let radius = look.radii;
            let (border, border_width) = look.border.unwrap_or((none, 0.0));
            if look.fill.a() > 0 || border_width > 0.0 {
                let mut p = shape(r, inner, radius, look.fill, border, border_width);
                if look.elevation != md3_design::tokens::Elevation::Level0 {
                    p = p.with_elevation(look.elevation);
                }
                out.push(p);
            }
            let opacity = mix.layer_opacity(
                self.flags(slot, focus_slot)
                    .opacity_with(self.disabled, &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(r, inner, radius, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(look.content), opacity);
                out.push(p);
            }
            // Focus-visible.
            if self.focused
                && focus_slot == slot
                && iron_engine_core::core::interaction::focus_visible()
            {
                out.push(shape(
                    r.inset(-2.0, -2.0),
                    clip,
                    [r.height * 0.5 + 2.0; 4],
                    none,
                    s.secondary,
                    2.0,
                ));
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
        let a = self.arrange(rect);
        let inner = clip.intersect(rect);
        let icon = self.sizes().icon_size;
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        for (i, r) in a.rects.iter().enumerate() {
            let (fill, content) = self.item_colors(s, &theme.state_layers(), i);
            let Some(entry) = self.entries.get(i) else {
                continue;
            };
            let item = &entry.item;
            let content = if item.is_separator() {
                content
            } else {
                self.slot_look(theme, &a, i, r.height, fill, content)
                    .0
                    .content
            };
            match item.kind {
                ToolbarItemKind::Icon(name) | ToolbarItemKind::Toggle(name, _) => {
                    let b = centered(*r, icon, icon);
                    let color = content.to_linear_f32_rgba();
                    match resolve_toolbar_icon(name) {
                        source @ (ToolbarIcon::Path(_) | ToolbarIcon::Symbol(..)) => out
                            .extend(source.command(b.x, b.y, icon as u32, color, inner.to_array())),
                        ToolbarIcon::Missing => {
                            // Marker: "?" in the error color over the outlined square.
                            let w = styled_text_width("?", &label);
                            out.push(styled_label_command(
                                "?",
                                r.x + (r.width - w) * 0.5,
                                *r,
                                &label,
                                s.error,
                                inner,
                            ));
                        }
                    }
                }
                ToolbarItemKind::Button => {
                    let w = styled_text_width(&item.label, &label);
                    out.push(styled_label_command(
                        &item.label,
                        r.x + (r.width - w) * 0.5,
                        *r,
                        &label,
                        content,
                        inner,
                    ));
                }
                ToolbarItemKind::Separator => {}
            }
        }
        if let Some(r) = a.overflow {
            let color = if self.disabled {
                disabled_content_with(s.on_surface, &theme.state_layers())
            } else {
                s.on_surface_variant
            };
            let color = self
                .slot_look(theme, &a, a.visible, r.height, Argb::TRANSPARENT, color)
                .0
                .content;
            let b = centered(r, icon, icon);
            out.push(TextDrawCommand::icon(
                md3_icons::Md3IconPaths::MORE_VERT,
                b.x,
                b.y,
                icon as u32,
                color.to_linear_f32_rgba(),
                inner.to_array(),
            ));
        }
    }

    fn requires_ordered_paint(&self) -> bool {
        self.menu.requires_ordered_paint()
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.menu
            .ordered_paint(rect, clip, theme, primitives, text, overlay, out);
    }

    fn has_open_popup(&self) -> bool {
        self.menu.is_open()
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(r) = self.arrange(rect).overflow {
            self.menu.render_overlay(r, clip, theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if let Some(r) = self.arrange(rect).overflow {
            self.menu.render_overlay_text(r, clip, theme, out);
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        self.last_rect.set(rect);
        let Some(r) = self.arrange(rect).overflow else {
            return;
        };
        let start = hits.len();
        self.menu.collect_overlay_hit_boxes(r, clip, hits, boxes);
        // The menu is not in the tree: its hit boxes point to the toolbar.
        for hit in hits.iter_mut().skip(start) {
            hit.id = self.id;
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover, press and the overflow menu: marks on every event.
        self.retained.mark(Dirty::ALL);
        // With the menu open the event arrives through the window's hit box: the geometry
        // is the one of the last paint.
        let known = self.last_rect.get();
        let rect = if self.menu.is_open() && known.width > 0.0 {
            known
        } else {
            self.last_rect.set(rect);
            rect
        };
        let a = self.arrange(rect);
        self.sync_menu(&a);
        let overflow = a.overflow;
        if self.menu.is_open() {
            if let Some(r) = overflow {
                return self.forward_to_menu(event, r);
            }
            self.menu.dismiss();
        }
        let (x, y) = (event.client_x, event.client_y);
        let on_overflow = overflow.is_some_and(|r| r.contains_point(x, y));
        let hit = self.hit(&a, x, y);
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                if let Some(r) = overflow {
                    self.menu.handle_event(event, r);
                }
                return EventResponse::Handled;
            }
            _ if self.disabled => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                if !self.item_enabled(self.focus) && self.focus < self.entries.len() {
                    self.focus = self.first_enabled().unwrap_or(self.entries.len());
                }
                return EventResponse::Handled;
            }
            _ => {}
        }
        let overflow_slot = a.visible;
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let now = if on_overflow {
                    Some(overflow_slot)
                } else {
                    hit
                };
                if std::mem::replace(&mut self.hovered, now) != now {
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
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::PointerDown { .. }
            | DomEventKind::PointerUp { .. }
            | DomEventKind::Click
                if on_overflow =>
            {
                self.pressed =
                    matches!(event.kind, DomEventKind::PointerDown { .. }).then_some(overflow_slot);
                if matches!(event.kind, DomEventKind::Click) {
                    self.focus = self.entries.len();
                }
                match overflow {
                    Some(r) => self
                        .forward_to_menu(event, r)
                        .merge(EventResponse::Consumed),
                    None => EventResponse::Ignored,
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
            DomEventKind::Click => match hit {
                Some(i) => self.activate(i),
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                if target == self.menu.id() {
                    self.focus = self.entries.len();
                    return match (activate, overflow) {
                        (true, Some(r)) => {
                            let (cx, cy) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
                            self.forward_to_menu(&DomEvent::click(cx, cy), r)
                        }
                        _ => EventResponse::Handled,
                    };
                }
                match self.entries.iter().position(|e| e.id == target) {
                    Some(i) if activate => self.activate(i),
                    Some(i) if self.item_enabled(i) => {
                        self.focus = i;
                        EventResponse::Handled
                    }
                    _ => {
                        // Overflow menu item.
                        match overflow {
                            Some(r) => self.forward_to_menu(event, r),
                            None => EventResponse::Ignored,
                        }
                    }
                }
            }
            DomEventKind::KeyDown { key_code: code, .. } => {
                let slot = self.roving_slot(&a);
                let on_overflow_focus = overflow.is_some() && slot == overflow_slot;
                if on_overflow_focus
                    && (is_activation_key(event)
                        || matches!(key_code(event), Some(KEY_DOWN | KEY_UP)))
                {
                    return match overflow {
                        Some(r) => self.forward_to_menu(event, r),
                        None => EventResponse::Ignored,
                    };
                }
                if is_activation_key(event) {
                    return self.activate(self.focus);
                }
                let Some(key) = KeyCode::from_vk(code) else {
                    return EventResponse::Ignored;
                };
                // In RTL the left arrow advances: swaps the horizontal arrows.
                let key = match (self.rtl, key) {
                    (true, KeyCode::ArrowLeft) => KeyCode::ArrowRight,
                    (true, KeyCode::ArrowRight) => KeyCode::ArrowLeft,
                    (_, key) => key,
                };
                let count = a.visible + usize::from(overflow.is_some());
                let mut roving = RovingFocus::horizontal(count).with_index(slot);
                let entries = &self.entries;
                let disabled = |i: usize| {
                    i < a.visible
                        && entries
                            .get(i)
                            .is_some_and(|e| e.item.disabled || e.item.is_separator())
                };
                match roving.handle_key(key, disabled) {
                    Some(next) => {
                        self.focus = self.slot_to_focus(&a, next);
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
            _ => EventResponse::Ignored,
        }
    }

    fn is_focusable(&self) -> bool {
        !self.disabled && !self.entries.is_empty()
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.menu.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.retained.mark(Dirty::TICK);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let hot = if self.fade.is_styled() {
            self.hot_slot()
        } else {
            None
        };
        let fading = self.fade.tick(|| hot, dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        iron_engine_core::core::widget::tick_child(&mut self.menu, dt) | fading
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let a = self.arrange(rect);
        let slot = self.roving_slot(&a);
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Toolbar, rect)
            .with_orientation(AccessibleOrientation::Horizontal)
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        node.active_descendant = if a.overflow.is_some() && slot == a.visible {
            Some(self.menu.id())
        } else {
            self.entries
                .get(slot)
                .filter(|e| !e.item.is_separator())
                .map(|e| e.id)
        };
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let a = self.arrange(rect);
        let mut nodes = Vec::new();
        for (i, r) in a.rects.iter().enumerate() {
            let Some(e) = self.entries.get(i) else {
                continue;
            };
            if e.item.is_separator() {
                continue;
            }
            let mut node = AccessibleNode::new(e.id, AccessibilityRole::Button, *r)
                .with_label(e.item.label.clone())
                .with_focusable(self.item_enabled(i))
                .with_disabled(self.disabled || e.item.disabled)
                .with_description(e.group.and_then(|g| self.groups.get(g).cloned()));
            if let Some(on) = e.item.toggled() {
                node = node.with_toggled(on);
            }
            nodes.push(node);
        }
        if let Some(r) = a.overflow {
            if let Some(node) = self.menu.accessibility_node(r) {
                nodes.push(node.with_focused(false));
            }
            nodes.extend(self.menu.virtual_accessibility_nodes(r));
        }
        nodes
    }
}
