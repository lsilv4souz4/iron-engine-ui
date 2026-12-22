//! # Material 3 Expressive FAB menu
//!
//! `Md3FabMenu` is a FAB (56 dp, `primary_container`) that opens a column of
//! pill-shaped items in the overlay layer, above the button and aligned to its
//! end side (below, if it does not fit above). Each item is 56 dp tall,
//! has 24 dp of padding, a 24 dp icon, 8 dp up to the label, 4 dp between
//! items and color `primary_container`; the button becomes a close circle
//! (`primary`, 20 dp icon). Measurements come from `ComponentMetrics::fab_menu`
//! (Compose's `FabMenuBaselineTokens`).
//!
//! Enter/Space open; with the menu open, arrows move the highlighted item, Home
//! and End jump to the ends, Enter/Space choose and Escape closes. Focus stays
//! trapped in the menu while it is open (focus scope). Clicking outside closes.
//! Choosing an item calls `on_select(index)` once and closes the menu;
//! `set_expanded` is silent. The entrance is a spring: the items slide out of the
//! button and appear; with reduced motion they appear ready.
//! Accessibility: button with `expanded` and virtual `MenuItem` items.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use md3_icons::Md3IconPaths;

use crate::prelude::*;
use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleHasPopup, AccessibleNode,
};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::{
    graph::{Owner, Signal},
    reactive::WidgetWakeBinding,
};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::LayoutEngine;

use super::expressive_support::{
    centered, disabled_container_with, disabled_content_with, is_activation_key, key_code, shape,
    state_layer, styled_label_command, styled_text_width, InteractionFlags, KEY_DOWN, KEY_END,
    KEY_ESCAPE, KEY_HOME, KEY_UP,
};
use super::rtl_support::mirror_rect;
use iron_controls::widget_kit::state_fade::{ItemFade, StateFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, VariantMode};

/// FAB menu item.
#[derive(Debug, Clone, PartialEq)]
pub struct FabMenuItem {
    /// Item label.
    pub label: String,
    /// Item icon.
    pub icon: &'static str,
    /// Indicates whether the item is disabled.
    pub disabled: bool,
    /// Material symbol of the item, drawn in place of `icon` with the embedded font (APP-S03).
    pub symbol: Option<char>,
}

impl FabMenuItem {
    /// Creates an item with a label and an icon.
    pub fn new(label: impl Into<String>, icon: &'static str) -> Self {
        Self {
            label: label.into(),
            icon,
            disabled: false,
            symbol: None,
        }
    }

    /// Material symbol by name; `icon` stays as the fallback (APP-S03).
    pub fn with_symbol(mut self, name: &str) -> Self {
        self.symbol = iron_controls::widget_kit::icon_lookup::symbol_codepoint("Md3FabMenu", name);
        self
    }

    with_disabled_builder!(
        /// Sets whether the item is disabled.
        field disabled
    );
}

type IndexCallback = Rc<dyn Fn(usize)>;

/// How the items of the [`Md3FabMenu`] open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FabMenuLayout {
    /// Column of pills with icon and label (M3 Expressive).
    #[default]
    List,
    /// Icon-only circular buttons, in a quarter circle around the FAB.
    /// The label becomes the item's accessible name.
    Radial,
}
type ToggleCallback = Rc<dyn Fn(bool)>;

/// FAB that opens a menu of items.
pub struct Md3FabMenu {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    metrics: UiMetrics,
    /// Text direction of the last layout. In RTL the list items line
    /// up with the FAB's left edge and put their icon on the right.
    rtl: bool,
    /// Widget identifier.
    pub id: WidgetId,
    name: String,
    icon: &'static str,
    /// Symbol of the closed button (APP-S03).
    symbol: Option<char>,
    /// Style of the menu's symbol font (button and items).
    symbol_style: md3_icons::MaterialSymbolStyle,
    items: Vec<FabMenuItem>,
    item_ids: Vec<WidgetId>,
    /// Virtual id of the open `Menu` the items nest in.
    menu_id: WidgetId,
    expanded: bool,
    disabled: bool,
    focus_item: Option<usize>,
    hovered: Option<Option<usize>>,
    pressed: Option<Option<usize>>,
    focused: bool,
    anchor: Cell<LayoutRect>,
    viewport: Cell<LayoutRect>,
    reveal: InteractiveTransition,
    wake_binding: WidgetWakeBinding,
    signal: Signal<bool>,
    /// Owns `signal`: freed with the widget.
    _owner: Owner,
    was_expanded: bool,
    on_select: Option<IndexCallback>,
    on_expanded_change: Option<ToggleCallback>,
    layout: FabMenuLayout,
    /// The FAB becomes a circle when opened (M3 Expressive); off by default.
    expressive_selection: bool,
    /// Per-instance changes over the theme's `Fab` slot for the FAB.
    style: StyleOverride,
    /// Per-instance changes over the theme's `ToolbarItem` slot for the
    /// menu items.
    item_style: StyleOverride,
    /// Style of the interaction state of each menu item; the fade follows
    /// the item under the pointer or the keyboard.
    fade: ItemFade<usize>,
    /// Style of the interaction state of the FAB (the theme's `Fab` slot).
    fab_fade: StateFade,
    /// Retained layout (a single node; the menu is the overlay).
    retained: Retained,
    /// The last `tick` reported the reveal moving or the expansion changing.
    animating: bool,
}

impl std::fmt::Debug for Md3FabMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3FabMenu")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("expanded", &self.expanded)
            .field("items", &self.items.len())
            .finish_non_exhaustive()
    }
}

impl Md3FabMenu {
    /// APP-S03: Material symbol of the closed button, by name; `icon` stays as the fallback.
    pub fn with_symbol(mut self, name: &str) -> Self {
        self.symbol = iron_controls::widget_kit::icon_lookup::symbol_codepoint("Md3FabMenu", name);
        self
    }

    /// APP-S03: style of the menu's symbol font (default Outlined).
    pub fn with_symbol_style(mut self, style: md3_icons::MaterialSymbolStyle) -> Self {
        self.symbol_style = style;
        self
    }

    /// `name` is the button's accessible name; `icon` is the closed icon.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, icon: &'static str, items: Vec<FabMenuItem>) -> Self {
        let owner = Owner::new();
        Self {
            motion_seen: Default::default(),
            metrics: UiMetrics::default(),
            rtl: false,
            id: WidgetId::next(),
            name: name.into(),
            icon,
            symbol: None,
            symbol_style: md3_icons::MaterialSymbolStyle::Outlined,
            item_ids: items.iter().map(|_| WidgetId::next()).collect(),
            menu_id: WidgetId::next(),
            items,
            expanded: false,
            disabled: false,
            focus_item: None,
            hovered: None,
            pressed: None,
            focused: false,
            anchor: Cell::new(LayoutRect::default()),
            viewport: Cell::new(LayoutRect::default()),
            reveal: InteractiveTransition::new(0.0, SpringPreset::DefaultSpatial),
            wake_binding: WidgetWakeBinding::default(),
            signal: Signal::new_in(&owner, false),
            _owner: owner,
            was_expanded: false,
            on_select: None,
            on_expanded_change: None,
            layout: FabMenuLayout::List,
            expressive_selection: false,
            style: StyleOverride::NONE,
            item_style: StyleOverride::NONE,
            fade: ItemFade::default(),
            fab_fade: StateFade::default(),
            retained: Retained::new(),
            animating: false,
        }
    }

    iron_controls::style_override_builders!();
    /// Per-instance style of the menu items.
    pub fn item_style(&self) -> &StyleOverride {
        &self.item_style
    }
    /// Per-instance style of the menu items: what it sets at rest replaces what
    /// each one paints by itself, and its state patches (hovered, pressed,
    /// focused, selected, disabled) go over the theme's `ToolbarItem` slot,
    /// for this component only.
    #[must_use]
    pub fn with_item_style(mut self, style: StyleOverride) -> Self {
        self.item_style = style;
        self
    }
    /// Changes the per-instance style of the menu items and repaints, only if it
    /// changed.
    pub fn set_item_style(&mut self, style: StyleOverride) {
        if self.item_style != style {
            self.item_style = style;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Pointer and keyboard flags of the FAB (`None`) or of a menu item.
    fn part_flags(&self, part: Option<usize>) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(part),
            pressed: self.pressed == Some(part),
            focused: self.focused && self.focus_item == part,
        }
    }

    /// The interaction state of the FAB; it is selected while the menu is
    /// open.
    fn fab_state(&self) -> InteractionState {
        self.part_flags(None).interaction(
            self.disabled,
            InteractionState::REST.selected(self.expanded),
        )
    }

    /// The interaction state of menu item `i`.
    fn item_state(&self, i: usize) -> InteractionState {
        let disabled = self.items.get(i).is_some_and(|item| item.disabled);
        self.part_flags(Some(i))
            .interaction(disabled, InteractionState::REST)
    }

    /// The menu item the pointer or the keyboard is on, with its state.
    fn hot_item(&self) -> Option<(usize, InteractionState)> {
        let focus = (self.focused && iron_engine_core::core::interaction::focus_visible())
            .then_some(self.focus_item);
        let i = self.pressed.or(self.hovered).or(focus)??;
        let enabled = self.items.get(i).is_some_and(|item| !item.disabled);
        enabled.then(|| (i, self.item_state(i)))
    }

    /// The state style of the FAB for a box `height` dp tall.
    fn fab_mix(&self, theme: &ThemeManager, height: f32) -> StateMix {
        self.fab_fade
            .mix(theme, StyleSlot::Fab, &self.style, height, || {
                self.fab_state()
            })
    }

    /// What the FAB paints in a box `height` dp tall: its own `fill`,
    /// `corner` and `content`, with the instance style and the style of its
    /// interaction state on top. While the menu is open the fill carries
    /// that state, so a resting instance fill does not replace it.
    fn fab_look(
        &self,
        theme: &ThemeManager,
        height: f32,
        fill: Argb,
        corner: f32,
        content: Argb,
    ) -> (OwnLook, StateMix) {
        let mix = self.fab_mix(theme, height);
        let own = OwnLook::flat(fill, [corner; 4], content);
        let mode = VariantMode::of(self.disabled, self.expanded);
        (
            own.styled(theme, StyleSlot::Fab, &self.style, mode, height, &mix),
            mix,
        )
    }

    /// What menu item `i` paints in a box `height` dp tall: its own `fill`
    /// and `content`, with the theme's `ToolbarItem` slot, the instance style
    /// and the style of its interaction state on top.
    fn item_look(
        &self,
        theme: &ThemeManager,
        i: usize,
        height: f32,
        fill: Argb,
        content: Argb,
    ) -> (OwnLook, StateMix) {
        let slot = StyleSlot::ToolbarItem;
        let mix = self.fade.mix(theme, slot, &self.item_style, height, i, || {
            self.item_state(i)
        });
        let own = OwnLook::flat(fill, [height * 0.5; 4], content);
        let disabled = self.items.get(i).is_some_and(|item| item.disabled);
        // The pill has a fill of its own, which a theme that restyles the
        // slot at rest does not replace.
        let mode = VariantMode::of(disabled, true);
        (
            own.styled(theme, slot, &self.item_style, mode, height, &mix),
            mix,
        )
    }

    /// Turns on the expressive shape of official M3: the FAB becomes a circle when
    /// the menu opens. Off by default: the shape stays fixed and only color and icon change.
    pub fn with_expressive_selection(mut self, on: bool) -> Self {
        self.expressive_selection = on;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Chooses between the column of pills (default) and the circular sub-items.
    pub fn with_layout(mut self, layout: FabMenuLayout) -> Self {
        self.layout = layout;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Layout of the items.
    pub fn menu_layout(&self) -> FabMenuLayout {
        self.layout
    }

    with_id_builder!();

    with_disabled_builder!(
        /// Sets whether the FAB is disabled.
        field disabled
    );

    /// Turns the item reveal animation on or off.
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.reveal.set_enabled(enabled);
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Starts the menu open (or closed) with no entrance animation: the
    /// items are fully revealed on the first frame and no callback fires.
    /// The button reports `expanded` to accessibility from the start.
    /// ```
    /// use iron_components::widgets::{FabMenuItem, Md3FabMenu};
    ///
    /// let menu = Md3FabMenu::new("Create", "add", vec![FabMenuItem::new("Note", "edit")])
    ///     .with_expanded(true);
    /// assert!(menu.is_expanded());
    /// assert_eq!(menu.reveal_progress(), 1.0);
    /// ```
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.set_expanded_inner(expanded);
        self.was_expanded = expanded;
        self.reveal.set_target(if expanded { 1.0 } else { 0.0 });
        self.reveal.finish();
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Called once when the user chooses an item.
    pub fn with_on_select(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_select = Some(Rc::new(callback));
        self
    }

    /// Called when the user opens or closes the menu.
    pub fn with_on_expanded_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_expanded_change = Some(Rc::new(callback));
        self
    }

    /// Menu items.
    pub fn items(&self) -> &[FabMenuItem] {
        &self.items
    }

    /// Identifiers of the menu items.
    pub fn item_ids(&self) -> &[WidgetId] {
        &self.item_ids
    }

    /// Indicates whether the menu is open.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Item highlighted by keyboard or pointer.
    pub fn highlighted(&self) -> Option<usize> {
        self.focus_item
    }

    /// Opening progress (0 to 1).
    pub fn reveal_progress(&self) -> f32 {
        self.reveal.value()
    }

    /// Opens or closes without callbacks.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.set_expanded_inner(expanded);
    }

    fn set_expanded_inner(&mut self, expanded: bool) {
        if self.expanded != expanded {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            self.expanded = expanded;
            self.signal.set_if_changed(expanded);
            if expanded {
                self.focus_item = None;
            } else {
                self.focus_item = None;
                self.hovered = None;
                self.pressed = None;
            }
        }
    }

    fn toggle_by_user(&mut self) -> EventResponse {
        let next = !self.expanded;
        self.set_expanded_inner(next);
        if let Some(cb) = &self.on_expanded_change {
            cb(next);
        }
        EventResponse::Consumed
    }

    fn close_by_user(&mut self) {
        if self.expanded {
            self.set_expanded_inner(false);
            if let Some(cb) = &self.on_expanded_change {
                cb(false);
            }
        }
    }

    fn select(&mut self, index: usize) -> EventResponse {
        if self.items.get(index).is_none_or(|i| i.disabled) {
            return EventResponse::Consumed;
        }
        if let Some(cb) = &self.on_select {
            cb(index);
        }
        self.close_by_user();
        EventResponse::Consumed
    }

    fn sizes(&self) -> &md3_design::FabMenuMetrics {
        &self.metrics.components().fab_menu
    }

    fn visible(&self) -> bool {
        self.expanded || self.reveal.value() > 0.0
    }

    /// Corner radius of the FAB shape for a box of `height`; shared by `render`
    /// and `focus_ring` (morphs from the FAB square to the open circle).
    fn corner_radius(&self, height: f32, theme: &ThemeManager) -> f32 {
        let r = theme.slot(StyleSlot::Fab, height).radii.top_left;
        if !self.expressive_selection {
            return r;
        }
        r + (height * 0.5 - r) * self.reveal.value().clamp(0.0, 1.0)
    }

    fn item_height(&self) -> f32 {
        self.sizes().item_height.max(
            self.metrics.type_style(TypeRole::TitleMedium).line_height
                + 2.0 * self.metrics.padding(16.0),
        )
    }

    fn item_width(&self, item: &FabMenuItem) -> f32 {
        let s = self.sizes();
        s.item_padding * 2.0
            + s.icon_size
            + s.icon_label_space
            + styled_text_width(&item.label, &self.metrics.type_style(TypeRole::TitleMedium))
    }

    /// Item rectangles with the opening at `t` (1 = open).
    fn item_rects_at(&self, anchor: LayoutRect, viewport: LayoutRect, t: f32) -> Vec<LayoutRect> {
        let s = *self.sizes();
        let n = self.items.len();
        if n == 0 {
            return Vec::new();
        }
        let h = self.item_height();
        if self.layout == FabMenuLayout::Radial {
            return self.radial_rects(anchor, viewport, t, h);
        }
        let total = n as f32 * h + (n - 1) as f32 * s.item_space;
        let above = anchor.y - s.close_space - total;
        let (top, toward) = if above >= viewport.y {
            (above, anchor.y)
        } else {
            (
                anchor.y + anchor.height + s.close_space,
                anchor.y + anchor.height,
            )
        };
        let shift = (1.0 - t) * (toward - top);
        self.items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let w = self.item_width(item);
                // Aligned to the FAB's end edge: its left one in RTL.
                let x = if self.rtl {
                    anchor.x
                } else {
                    anchor.x + anchor.width - w
                };
                LayoutRect::new(x, top + i as f32 * (h + s.item_space) + shift, w, h)
            })
            .collect()
    }

    /// Circular sub-items of diameter `h` in a quarter circle: opens upward
    /// and toward the side with more room in the `viewport`.
    fn radial_rects(
        &self,
        anchor: LayoutRect,
        viewport: LayoutRect,
        t: f32,
        h: f32,
    ) -> Vec<LayoutRect> {
        let s = *self.sizes();
        let n = self.items.len();
        let (cx, cy) = (
            anchor.x + anchor.width * 0.5,
            anchor.y + anchor.height * 0.5,
        );
        let step = if n > 1 {
            std::f32::consts::FRAC_PI_2 / (n - 1) as f32
        } else {
            0.0
        };
        let min_gap = if n > 1 {
            (h + s.item_space) / (2.0 * (step * 0.5).sin())
        } else {
            0.0
        };
        let radius =
            (anchor.width.max(anchor.height) * 0.5 + s.close_space + h * 0.5).max(min_gap) * t;
        let up = if cy - viewport.y >= viewport.y + viewport.height - cy {
            -1.0
        } else {
            1.0
        };
        let left = if cx - viewport.x >= viewport.x + viewport.width - cx {
            -1.0
        } else {
            1.0
        };
        (0..n)
            .map(|i| {
                // 0 = vertical, above (or below) the FAB; the last one, horizontal.
                let a = if n > 1 {
                    step * i as f32
                } else {
                    std::f32::consts::FRAC_PI_4
                };
                let x = cx + left * radius * a.sin();
                let y = cy + up * radius * a.cos();
                LayoutRect::new(x - h * 0.5, y - h * 0.5, h, h)
            })
            .collect()
    }

    /// Corner radius of the FAB for a box of height `height` (changes on
    /// opening only in expressive mode).
    pub fn fab_corner_radius(&self, height: f32, theme: &ThemeManager) -> f32 {
        self.corner_radius(height, theme)
    }

    /// Final item rectangles (menu open).
    pub fn item_rects(&self, anchor: LayoutRect, viewport: LayoutRect) -> Vec<LayoutRect> {
        self.item_rects_at(anchor, viewport, 1.0)
    }

    fn item_at(&self, anchor: LayoutRect, viewport: LayoutRect, x: f32, y: f32) -> Option<usize> {
        self.item_rects(anchor, viewport)
            .iter()
            .position(|r| r.contains_point(x, y))
    }

    fn move_focus(&mut self, delta: i32) {
        let n = self.items.len() as i32;
        if n == 0 {
            return;
        }
        // Without a highlight, the up arrow goes to the topmost item and the down arrow
        // to the one closest to the button.
        let mut i = match self.focus_item {
            Some(i) => i as i32,
            None => {
                if delta > 0 {
                    -1
                } else {
                    n
                }
            }
        };
        for _ in 0..n {
            i = (i + delta).rem_euclid(n);
            if self
                .items
                .get(i as usize)
                .is_some_and(|item| !item.disabled)
            {
                self.focus_item = Some(i as usize);
                return;
            }
        }
    }

    fn colors(
        &self,
        s: &md3_design::color::DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
    ) -> (Argb, Argb) {
        if self.disabled {
            (
                disabled_container_with(s.on_surface, levels),
                disabled_content_with(s.on_surface, levels),
            )
        } else if self.reveal.value() > 0.5 {
            (s.primary, s.on_primary)
        } else {
            (s.primary_container, s.on_primary_container)
        }
    }

    fn anchor_for(&self, rect: LayoutRect) -> LayoutRect {
        if self.expanded && self.anchor.get().width > 0.0 {
            self.anchor.get()
        } else {
            rect
        }
    }
}

impl Md3FabMenu {
    /// Pointer, focus and key handling of the button and of the open items.
    fn handle_fab_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.hovered = None;
                self.pressed = None;
                return EventResponse::Handled;
            }
            _ if self.disabled => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            _ => {}
        }
        let anchor = self.anchor_for(rect);
        let viewport = self.viewport.get();
        let over_fab = anchor.contains_point(event.client_x, event.client_y);
        let item = if self.expanded {
            self.item_at(anchor, viewport, event.client_x, event.client_y)
        } else {
            None
        };
        let target: Option<Option<usize>> = if over_fab { Some(None) } else { item.map(Some) };
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, target);
                if let Some(Some(i)) = target {
                    if self.items.get(i).is_some_and(|item| !item.disabled) {
                        self.focus_item = Some(i);
                    }
                }
                if previous != target {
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
            DomEventKind::PointerDown { .. } => {
                if target.is_some() {
                    self.pressed = target;
                }
                if target.is_some() || self.expanded {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerUp { .. } => {
                let was = self.pressed.take();
                if was.is_some() || self.expanded {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match target {
                Some(None) => self.toggle_by_user(),
                Some(Some(i)) => self.select(i),
                None if self.expanded => {
                    self.close_by_user();
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                match self.item_ids.iter().position(|id| *id == target) {
                    Some(i) if self.expanded && activate => self.select(i),
                    Some(i)
                        if self.expanded
                            && self.items.get(i).is_some_and(|item| !item.disabled) =>
                    {
                        self.focus_item = Some(i);
                        EventResponse::Handled
                    }
                    _ => EventResponse::Ignored,
                }
            }
            _ if is_activation_key(event) => {
                if self.expanded {
                    match self.focus_item {
                        Some(i) => self.select(i),
                        None => self.toggle_by_user(),
                    }
                } else {
                    self.toggle_by_user()
                }
            }
            _ => match key_code(event) {
                Some(KEY_ESCAPE) if self.expanded => {
                    self.close_by_user();
                    EventResponse::Consumed
                }
                Some(KEY_DOWN) if !self.expanded => self.toggle_by_user(),
                Some(KEY_UP) if !self.expanded => self.toggle_by_user(),
                Some(KEY_UP) => {
                    self.move_focus(-1);
                    EventResponse::Consumed
                }
                Some(KEY_DOWN) => {
                    self.move_focus(1);
                    EventResponse::Consumed
                }
                Some(KEY_HOME) if self.expanded => {
                    self.focus_item = None;
                    self.move_focus(1);
                    EventResponse::Consumed
                }
                Some(KEY_END) if self.expanded => {
                    self.focus_item = None;
                    self.move_focus(-1);
                    EventResponse::Consumed
                }
                _ => EventResponse::Ignored,
            },
        }
    }
}

impl Widget for Md3FabMenu {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    /// Idle when the reveal spring is at rest and the expansion has been seen by `tick`.
    fn tick_idle(&self) -> bool {
        !self.animating && !self.retained.flags().needs_tick()
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // Items paint their own focus ring in render_overlay (the central ring
        // is clipped to the FAB box), so only the FAB itself uses Shape.
        if self.focus_item.is_some() {
            return iron_engine_core::core::widget::FocusRing::Own;
        }
        iron_engine_core::core::widget::FocusRing::slot_morph(
            theme,
            rect,
            StyleSlot::Fab,
            if self.expressive_selection {
                self.reveal.value()
            } else {
                0.0
            },
        )
        .outside(theme)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn requires_ordered_paint(&self) -> bool {
        self.visible()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.reveal.set_motion(&ctx.motion);
        self.metrics = ctx.ui_metrics;
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let fab_state = self.fab_state();
        if self
            .fade
            .sync(StyleSlot::ToolbarItem, &self.item_style, ctx)
            | self
                .fab_fade
                .sync(StyleSlot::Fab, &self.style, ctx, || fab_state)
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        self.viewport.set(LayoutRect::new(
            0.0,
            0.0,
            ctx.viewport_width,
            ctx.viewport_height,
        ));
        let side = self
            .sizes()
            .fab_size
            .max(self.metrics.components().touch_target);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(side))
            .with_height(CssValue::Dp(side));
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
        self.anchor.set(rect);
        let s = theme.scheme();
        let (container, content) = self.colors(s, &theme.state_layers());
        // Closed: rounded square of the FAB; open: circle.
        let corner = self.corner_radius(rect.height, theme);
        // The FAB keeps its own fill and corner and paints flat; the instance
        // style and the state style of the `Fab` slot go on top.
        let (look, mix) = self.fab_look(theme, rect.height, container, corner, content);
        let radii = look.radii;
        let (border, border_width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
        let mut container = shape(rect, clip, radii, look.fill, border, border_width);
        if look.is_raised() {
            container = container.with_elevation(look.elevation);
        }
        out.push(container);
        let opacity = mix.layer_opacity(
            self.part_flags(None)
                .opacity_with(self.disabled, &theme.state_layers()),
        );
        if opacity > 0.0 {
            let mut p = shape(rect, clip, radii, Argb::TRANSPARENT, Argb::TRANSPARENT, 0.0);
            p.state_color = state_layer(mix.layer_color(look.content), opacity);
            out.push(p);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (container, content) = self.colors(theme.scheme(), &theme.state_layers());
        let corner = self.corner_radius(rect.height, theme);
        let content = self
            .fab_look(theme, rect.height, container, corner, content)
            .0
            .content;
        let (path, size) = if self.reveal.value() > 0.5 {
            (Md3IconPaths::CLOSE, self.sizes().close_icon_size)
        } else {
            (self.icon, self.sizes().icon_size)
        };
        let b = centered(rect, size, size);
        // The symbol counts only with the menu closed; open, the close X stays SVG.
        let symbol = if self.reveal.value() > 0.5 {
            None
        } else {
            self.symbol
        };
        if let Some(cmd) = crate::widgets::expressive_support::symbol_command(
            symbol,
            self.symbol_style,
            b.x,
            b.y,
            size as u32,
            content.to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ) {
            out.push(cmd);
            return;
        }
        out.push(TextDrawCommand::icon(
            path,
            b.x,
            b.y,
            size as u32,
            content.to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ));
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
        self.anchor.set(rect);
        self.viewport.set(clip);
        if !self.visible() {
            return;
        }
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let t = self.reveal.value().clamp(0.0, 1.0);
        for (i, r) in self.item_rects_at(rect, clip, t).into_iter().enumerate() {
            let Some(item) = self.items.get(i) else {
                continue;
            };
            let fill = if item.disabled {
                disabled_container_with(s.on_surface, &theme.state_layers())
            } else {
                s.primary_container
            };
            let (look, mix) = self.item_look(theme, i, r.height, fill, s.on_primary_container);
            let (border, border_width) = look.border.unwrap_or((none, 0.0));
            let mut pill = shape(r, clip, look.radii, look.fill, border, border_width);
            if look.is_raised() {
                pill = pill.with_elevation(look.elevation);
            }
            out.push(pill);
            let opacity = mix.layer_opacity(
                self.part_flags(Some(i))
                    .opacity_with(item.disabled, &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(r, clip, look.radii, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(look.content), opacity);
                out.push(p);
            }
            // Focus-visible.
            if self.focused
                && self.focus_item == Some(i)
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

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.visible() {
            return;
        }
        let s = theme.scheme();
        let t = self.reveal.value().clamp(0.0, 1.0);
        let label_style = self.metrics.type_style(TypeRole::TitleMedium);
        let sz = *self.sizes();
        for (i, r) in self.item_rects_at(rect, clip, t).into_iter().enumerate() {
            let Some(item) = self.items.get(i) else {
                continue;
            };
            let color = if item.disabled {
                disabled_content_with(s.on_surface, &theme.state_layers())
            } else {
                s.on_primary_container
            };
            let color = self
                .item_look(theme, i, r.height, Argb::TRANSPARENT, color)
                .0
                .content;
            let inset = if self.layout == FabMenuLayout::Radial {
                (r.width - sz.icon_size) * 0.5
            } else {
                sz.item_padding
            };
            // The icon leads the pill: on its right in RTL.
            let rtl = self.rtl && self.layout != FabMenuLayout::Radial;
            let ltr_icon = LayoutRect::new(
                r.x + inset,
                r.y + (r.height - sz.icon_size) * 0.5,
                sz.icon_size,
                sz.icon_size,
            );
            let icon = mirror_rect(ltr_icon, r, rtl);
            match crate::widgets::expressive_support::symbol_command(
                item.symbol,
                self.symbol_style,
                icon.x,
                icon.y,
                sz.icon_size as u32,
                color.to_linear_f32_rgba(),
                clip.intersect(r).to_array(),
            ) {
                Some(cmd) => out.push(cmd),
                None => out.push(TextDrawCommand::icon(
                    item.icon,
                    icon.x,
                    icon.y,
                    sz.icon_size as u32,
                    color.to_linear_f32_rgba(),
                    clip.intersect(r).to_array(),
                )),
            }
            if self.layout == FabMenuLayout::Radial {
                continue;
            }
            let label_x = ltr_icon.x + sz.icon_size + sz.icon_label_space;
            let label_x = if rtl {
                mirror_rect(
                    LayoutRect::new(
                        label_x,
                        r.y,
                        styled_text_width(&item.label, &label_style),
                        r.height,
                    ),
                    r,
                    true,
                )
                .x
            } else {
                label_x
            };
            out.push(styled_label_command(
                &item.label,
                label_x,
                r,
                &label_style,
                color,
                clip.intersect(r),
            ));
        }
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        _: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if overlay && self.visible() {
            let mut commands = Vec::new();
            iron_engine_core::scene::paint::append_paint(&mut commands, primitives, text);
            out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                matrix: Affine2::IDENTITY,
                clip,
                opacity: self.reveal.value().clamp(0.0, 1.0),
                commands,
            });
        } else {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        self.anchor.set(rect);
        self.viewport.set(clip);
        if self.expanded {
            hits.push(WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: clip,
                clip,
                z_layer: 10,
                is_focusable: true,
            });
        }
    }

    fn has_open_popup(&self) -> bool {
        self.expanded
    }

    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        self.expanded.then(|| KeyboardFocusScope {
            owner: self.id,
            members: vec![self.id],
        })
    }

    fn dismiss_active_modal(&mut self) -> bool {
        if self.expanded {
            self.close_by_user();
            true
        } else {
            false
        }
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let response = self.handle_fab_event(event, rect);
        // Hover, press, focus, highlight and expansion changes all answer something
        // other than Ignored.
        if !matches!(response, EventResponse::Ignored) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        response
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.fade.set_reduced_motion(reduced);
        self.fab_fade.set_reduced_motion(reduced);
        self.reveal.set_reduced_motion(reduced);
        self.reveal
            .set_target(if self.expanded { 1.0 } else { 0.0 });
    }

    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake_binding.bind(&self.signal, wakeup);
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.reveal
            .set_target(if self.expanded { 1.0 } else { 0.0 });
        let moving = self.reveal.tick(dt);
        let changed = self.expanded != self.was_expanded;
        self.was_expanded = self.expanded;
        let hot = if self.fade.is_styled() && self.visible() {
            self.hot_item()
        } else {
            None
        };
        let fab = self.fab_fade.is_styled().then(|| self.fab_state());
        let fading =
            self.fade.tick(|| hot, dt) | self.fab_fade.tick(|| fab.unwrap_or_default(), dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.animating = moving | changed | fading;
        self.animating
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node =
            AccessibleNode::new(self.id, AccessibilityRole::Button, self.anchor_for(rect))
                .with_label(self.name.clone())
                .with_expanded(self.expanded)
                .with_has_popup(AccessibleHasPopup::Menu)
                .with_focusable(!self.disabled)
                .with_focused(self.focused && !self.disabled)
                .with_disabled(self.disabled);
        if self.expanded && !self.items.is_empty() {
            // The button controls its open menu (`aria-controls`).
            node.controls = vec![self.menu_id];
        }
        node.active_descendant = self
            .expanded
            .then_some(self.focus_item)
            .flatten()
            .and_then(|i| self.item_ids.get(i).copied());
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        if !self.expanded {
            return Vec::new();
        }
        let anchor = self.anchor_for(rect);
        let rects = self.item_rects(anchor, self.viewport.get());
        if rects.is_empty() {
            return Vec::new();
        }
        // The APG menu button: a `Menu` covering the items, with the items
        // nested inside it.
        let mut area: Option<LayoutRect> = None;
        for r in &rects {
            area = Some(match area {
                None => *r,
                Some(a) => {
                    let (left, top) = (a.x.min(r.x), a.y.min(r.y));
                    let right = (a.x + a.width).max(r.x + r.width);
                    let bottom = (a.y + a.height).max(r.y + r.height);
                    LayoutRect::new(left, top, right - left, bottom - top)
                }
            });
        }
        let mut nodes = vec![AccessibleNode::new(
            self.menu_id,
            AccessibilityRole::Menu,
            area.unwrap_or(anchor),
        )
        .with_label(self.name.clone())];
        nodes.extend(rects.into_iter().enumerate().filter_map(|(i, r)| {
            let (Some(id), Some(item)) = (self.item_ids.get(i), self.items.get(i)) else {
                return None;
            };
            Some(
                AccessibleNode::new(*id, AccessibilityRole::MenuItem, r)
                    .with_label(item.label.clone())
                    .with_position(i + 1, self.items.len())
                    .with_focusable(!item.disabled)
                    .with_disabled(item.disabled)
                    .with_virtual_parent(self.menu_id),
            )
        }));
        nodes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg_attr(feature = "inspector", track_caller)]
    fn menu() -> Md3FabMenu {
        Md3FabMenu::new(
            "Create",
            "add",
            vec![FabMenuItem::new("A", "edit"), FabMenuItem::new("B", "star")],
        )
    }

    #[test]
    fn wrong_symbol_name_warns_once_and_right_name_resolves() {
        let m = menu()
            .with_symbol("fab_wrong_symbol_name")
            .with_symbol("fab_wrong_symbol_name");
        assert_eq!(m.symbol, None);
        let warned = iron_controls::widget_kit::icon_lookup::warned_icon_names();
        let n = warned
            .iter()
            .filter(|n| n.as_str() == "fab_wrong_symbol_name")
            .count();
        assert_eq!(n, usize::from(cfg!(debug_assertions)));
        let ok = menu().with_symbol("undo");
        assert_eq!(
            ok.symbol,
            md3_icons::find_symbol("undo").map(|s| s.codepoint)
        );
    }

    #[test]
    fn default_starts_closed() {
        let m = menu();
        assert!(!m.is_expanded());
        assert_eq!(m.reveal_progress(), 0.0);
    }

    #[test]
    fn with_expanded_starts_open_without_animation() {
        let mut m = menu().with_animated_reveal(true).with_expanded(true);
        assert!(m.is_expanded());
        assert_eq!(m.reveal_progress(), 1.0);
        // Nothing to animate or report on the first tick: idle from the start.
        assert!(!m.tick(1.0 / 60.0));
        assert_eq!(m.reveal_progress(), 1.0);
        let rect = LayoutRect::new(0.0, 0.0, 56.0, 56.0);
        let node = m.accessibility_node(rect).map(|n| n.expanded);
        assert_eq!(node, Some(Some(true)));
    }

    #[test]
    fn with_expanded_false_is_default() {
        let mut m = menu().with_expanded(false);
        assert!(!m.is_expanded());
        assert!(!m.tick(1.0 / 60.0));
    }

    #[test]
    fn started_open_closes_by_escape() {
        let mut m = menu().with_expanded(true);
        m.set_expanded(false);
        assert!(!m.is_expanded());
        assert!(m.tick(1.0 / 60.0));
    }
}
