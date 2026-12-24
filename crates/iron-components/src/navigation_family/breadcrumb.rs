//! # Breadcrumb trail
//!
//! `Md3Breadcrumb` shows the screen hierarchy as links separated by a
//! character (`›` by default). The last item is the current page: it appears in
//! `on_surface`, is not actionable and carries `current = page`.
//!
//! When there are more than `max_visible` items, or the items do not fit the width, the
//! trail collapses to: first item, a "…" button and the last items
//! (`max_visible - 2`, at least 1). The hidden items open in a menu anchored to the
//! button, through the [`PopupHost`], and the menu picks a hidden item.
//!
//! Keyboard (APG, roving): the trail has a single Tab stop. Left and
//! Right (and Home and End) walk through the visible links and the "…" button; Enter and
//! Space activate. In the menu, the arrows choose and Escape closes, returning focus
//! to the button. The links are `Link`; the trail is `Navigation`, named by
//! the locale's default text (see `with_label`).
//!
//! Limitations: the labels are not ellipsized (the host clip cuts what
//! is left over); the spacings are constants in dp, not theme tokens; the "…" button
//! does not toggle on a repeated click outside the button's area.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleCurrent, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use iron_controls::menus::menu::{Md3ContextMenu, Md3MenuItem};
use iron_controls::menus::menu_cascade::MenuIds;
use iron_controls::popup_host::PopupHost;
use iron_controls::widget_kit::expressive_support::{
    is_activation_key, key_code, shape, state_layer, styled_label_command, styled_text_width,
    InteractionFlags,
};
use iron_controls::widget_kit::menu_nodes::{link_trigger, MenuLink, MenuNodes as _};
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, VariantMode};

const OVERFLOW_TEXT: &str = "…";
const DEFAULT_MAX_VISIBLE: usize = 4;
const DEFAULT_SEPARATOR: char = '›';
const ICON: u32 = 18;

/// A trail item. `icon` is an optional icon name, to the left of the label.
#[derive(Debug, Clone, PartialEq)]
pub struct BreadcrumbItem {
    /// Label of the item.
    pub label: String,
    /// Optional icon name, to the left of the label.
    pub icon: Option<&'static str>,
    /// The address the item leads to (`/customers`). The item is
    /// then a real link: its accessibility node carries the URL (an
    /// `<a href>` in the web mirror), and Ctrl+click or the middle button
    /// call [`Md3Breadcrumb::with_on_open_in_new_tab`].
    pub href: Option<String>,
}

impl BreadcrumbItem {
    /// Creates an item with the given label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            href: None,
        }
    }

    /// Sets the address the item leads to (see [`BreadcrumbItem::href`]).
    pub fn with_href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into()).filter(|h| !h.is_empty());
        self
    }

    /// Sets the icon of the item.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Focus stop of the row: a visible item or the "…" button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Item(usize),
    Overflow,
}

/// Visible stops, in order, for a width.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    slots: Vec<Stop>,
}

/// Row of links: layout, painting, keyboard and semantics. It is the anchor of the
/// [`PopupHost`] of [`Md3Breadcrumb`].
struct Crumbs {
    metrics: UiMetrics,
    id: WidgetId,
    items: Vec<BreadcrumbItem>,
    item_ids: Vec<WidgetId>,
    overflow_id: WidgetId,
    separator: char,
    max_visible: usize,
    /// Index of the stop with focus (roving).
    focus: usize,
    focused: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    on_navigate: Option<Rc<dyn Fn(usize)>>,
    /// Ctrl+click or middle click on an item with an address.
    on_open_new: Option<Rc<dyn Fn(usize)>>,
    /// The "…" button was activated; the owner opens the menu after the event.
    overflow_requested: Cell<bool>,
    /// Text direction of the last layout: mirrors Left/Right.
    rtl: bool,
    strings: &'static UiStrings,
    /// Name of the trail; `None` uses the locale's default.
    label: Option<String>,
    /// The plan of the last width asked, with what it read (the
    /// items never change after construction). Every pointer move, paint
    /// and key would plan the trail again, shaping every label.
    plan_memo: RefCell<Option<PlanMemo>>,
    /// Per-instance changes over the theme's `Breadcrumb` slot.
    style_override: StyleOverride,
    /// Style of the interaction state of each stop, by position in the row;
    /// the fade follows the stop under the pointer or the keyboard.
    fade: ItemFade<Stop>,
}

/// What [`Crumbs::plan`] read, and its answer.
struct PlanMemo {
    width: u32,
    max_visible: usize,
    separator: char,
    metrics: UiMetrics,
    plan: Plan,
}

impl std::fmt::Debug for Crumbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crumbs")
            .field("items", &self.items)
            .field("focus", &self.focus)
            .field("max_visible", &self.max_visible)
            .finish_non_exhaustive()
    }
}

impl Crumbs {
    /// Takes what layout reads from `ctx` and returns the row's style.
    fn prepare(&mut self, ctx: &CssContext) -> FlexDivStyle {
        self.metrics = ctx.ui_metrics;
        self.rtl = ctx.is_rtl();
        self.strings = ctx.strings();
        let height = self.metrics.row_height(self.touch(), 20.0, 14.0);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        style
    }

    fn touch(&self) -> f32 {
        self.metrics.components().touch_target
    }

    /// Pointer and keyboard flags of the stop at position `i` of the row.
    fn stop_flags(&self, i: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(i),
            pressed: self.pressed == Some(i),
            focused: self.focused && self.focus == i,
        }
    }

    /// The interaction state of `stop`, at position `i` of the row. The
    /// current page (the last item) is the selected one.
    fn stop_state(&self, i: usize, stop: Stop) -> InteractionState {
        let current = stop == Stop::Item(self.items.len().saturating_sub(1));
        self.stop_flags(i)
            .interaction(false, InteractionState::REST.selected(current))
    }

    /// The stop the pointer or the keyboard is on, with its state. The stop
    /// is read from the plan of the last width asked: the one the pointer
    /// and the paint used.
    fn hot_stop(&self) -> Option<(Stop, InteractionState)> {
        let focus = (self.focused && iron_engine_core::core::interaction::focus_visible())
            .then_some(self.focus);
        let i = self.pressed.or(self.hovered).or(focus)?;
        let stop = self
            .plan_memo
            .borrow()
            .as_ref()
            .and_then(|memo| memo.plan.slots.get(i).copied())?;
        // Keyed by the stop, not by its position: a new plan (another width,
        // another list) does not hand the fade to a neighbour.
        Some((stop, self.stop_state(i, stop)))
    }

    /// What `stop` paints at position `i`, `height` dp tall: no container and
    /// `content` by itself, with the theme's `Breadcrumb` slot, the instance
    /// style and the style of its interaction state on top.
    fn stop_look(
        &self,
        theme: &ThemeManager,
        i: usize,
        stop: Stop,
        height: f32,
        content: Argb,
    ) -> (OwnLook, StateMix) {
        let slot = StyleSlot::Breadcrumb;
        let mix = self
            .fade
            .mix(theme, slot, &self.style_override, height, stop, || {
                self.stop_state(i, stop)
            });
        let own = OwnLook::flat(Argb::TRANSPARENT, [height * 0.5; 4], content);
        let current = stop == Stop::Item(self.items.len().saturating_sub(1));
        let mode = VariantMode::of(false, current);
        (
            own.styled(theme, slot, &self.style_override, mode, height, &mix),
            mix,
        )
    }

    /// Call from `layout`: records whether the `Breadcrumb` slot has state
    /// patches. Returns `true` when that changed (the owner repaints).
    fn sync_style(&mut self, ctx: &CssContext) -> bool {
        self.fade
            .sync(StyleSlot::Breadcrumb, &self.style_override, ctx)
    }

    /// Advances the state style. Returns `true` while it is changing.
    fn tick_style(&mut self, dt: f32) -> bool {
        let hot = if self.fade.is_styled() {
            self.hot_stop()
        } else {
            None
        };
        self.fade.tick(|| hot, dt)
    }

    fn style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::LabelLarge)
    }

    fn gap_width(&self, style: &TypeStyle) -> f32 {
        styled_text_width(&self.separator.to_string(), style)
            + 2.0 * self.metrics.components().breadcrumb.separator_gap
    }

    fn slot_width(&self, stop: Stop, style: &TypeStyle) -> f32 {
        match stop {
            Stop::Item(i) => {
                let Some(item) = self.items.get(i) else {
                    return 0.0;
                };
                let icon = if item.icon.is_some() {
                    ICON as f32 + self.metrics.components().breadcrumb.icon_gap
                } else {
                    0.0
                };
                styled_text_width(&item.label, style)
                    + icon
                    + 2.0 * self.metrics.components().breadcrumb.link_padding
            }
            Stop::Overflow => self.touch(),
        }
    }

    fn span(&self, plan: &Plan, style: &TypeStyle) -> f32 {
        let slots: f32 = plan.slots.iter().map(|s| self.slot_width(*s, style)).sum();
        slots + plan.slots.len().saturating_sub(1) as f32 * self.gap_width(style)
    }

    /// Stops for `width`: everything when it fits and `n <= max_visible`; otherwise
    /// first, "…" and the longest tail that fits (at most
    /// `max_visible - 2`, and at least one item).
    fn plan(&self, width: f32) -> Plan {
        let fits = |m: &PlanMemo| {
            m.width == width.to_bits()
                && m.max_visible == self.max_visible
                && m.separator == self.separator
                && m.metrics == self.metrics
        };
        if let Ok(memo) = self.plan_memo.try_borrow() {
            if let Some(memo) = memo.as_ref().filter(|m| fits(m)) {
                return memo.plan.clone();
            }
        }
        let plan = self.measure_plan(width);
        if let Ok(mut memo) = self.plan_memo.try_borrow_mut() {
            *memo = Some(PlanMemo {
                width: width.to_bits(),
                max_visible: self.max_visible,
                separator: self.separator,
                metrics: self.metrics,
                plan: plan.clone(),
            });
        }
        plan
    }

    fn measure_plan(&self, width: f32) -> Plan {
        let style = self.style();
        let n = self.items.len();
        let all = Plan {
            slots: (0..n).map(Stop::Item).collect(),
        };
        let fits = |p: &Plan| self.span(p, &style) <= width + 0.5;
        if n < 3 || (n <= self.max_visible && fits(&all)) {
            return all;
        }
        let cap = self.max_visible.saturating_sub(2).max(1).min(n - 2);
        for tail in (1..=cap).rev() {
            let mut slots = vec![Stop::Item(0), Stop::Overflow];
            slots.extend((n - tail..n).map(Stop::Item));
            let plan = Plan { slots };
            if tail == 1 || fits(&plan) {
                return plan;
            }
        }
        all
    }

    /// Items hidden by the trail for `width`, in order.
    fn hidden(&self, width: f32) -> Vec<usize> {
        let plan = self.plan(width);
        (0..self.items.len())
            .filter(|i| !plan.slots.contains(&Stop::Item(*i)))
            .collect()
    }

    /// Slot rectangles in trail order. In RTL the trail runs
    /// from the right edge (first item at the right, current page at the left).
    /// A trail still wider than `rect` once collapsed takes the excess from
    /// the current page, whose label then ends in an ellipsis.
    fn slot_rects(&self, rect: LayoutRect, plan: &Plan) -> Vec<LayoutRect> {
        let style = self.style();
        let gap = self.gap_width(&style);
        let rtl = self.rtl;
        let excess = (self.span(plan, &style) - rect.width).max(0.0);
        let current = Stop::Item(self.items.len().saturating_sub(1));
        let mut x = if rtl { rect.x + rect.width } else { rect.x };
        plan.slots
            .iter()
            .map(|s| {
                let mut w = self.slot_width(*s, &style);
                if *s == current {
                    w = (w - excess).max(w.min(self.touch()));
                }
                if rtl {
                    x -= w;
                    let r = LayoutRect::new(x, rect.y, w, rect.height);
                    x -= gap;
                    r
                } else {
                    let r = LayoutRect::new(x, rect.y, w, rect.height);
                    x += w + gap;
                    r
                }
            })
            .collect()
    }

    /// Rectangle of the "…" button (`rect` itself when the trail does not collapse).
    fn overflow_rect(&self, rect: LayoutRect) -> LayoutRect {
        let plan = self.plan(rect.width);
        plan.slots
            .iter()
            .position(|s| *s == Stop::Overflow)
            .and_then(|k| self.slot_rects(rect, &plan).get(k).copied())
            .unwrap_or(rect)
    }

    fn stop_id(&self, stop: Stop) -> WidgetId {
        match stop {
            Stop::Item(i) => self.item_ids.get(i).copied().unwrap_or(self.overflow_id),
            Stop::Overflow => self.overflow_id,
        }
    }

    /// The hand over a crumb that navigates (every one but the
    /// current page), the arrow over the "…" button.
    fn cursor_over(
        &self,
        rect: LayoutRect,
        x: f32,
        y: f32,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        use iron_engine_core::core::cursor::CursorIcon;
        if !rect.contains_point(x, y) {
            return None;
        }
        let plan = self.plan(rect.width);
        let slot = self
            .slot_rects(rect, &plan)
            .iter()
            .position(|r| r.contains_point(x, y))?;
        match plan.slots.get(slot)? {
            Stop::Item(i) if i + 1 < self.items.len() => Some(CursorIcon::Pointer),
            Stop::Item(_) => None,
            Stop::Overflow => Some(CursorIcon::Default),
        }
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        if !rect.contains_point(x, y) {
            return None;
        }
        let plan = self.plan(rect.width);
        self.slot_rects(rect, &plan)
            .iter()
            .position(|r| r.contains_point(x, y))
    }

    fn navigate(&self, item: usize) {
        if item + 1 < self.items.len() {
            if let Some(cb) = &self.on_navigate {
                cb(item);
            }
        }
    }

    /// Opens the item in a new tab, when it has an address and the
    /// owner listens. `false` otherwise (the caller navigates as usual).
    fn open_new(&self, stop: Stop) -> bool {
        let Stop::Item(item) = stop else {
            return false;
        };
        let linked =
            item + 1 < self.items.len() && self.items.get(item).is_some_and(|i| i.href.is_some());
        match (&self.on_open_new, linked) {
            (Some(cb), true) => {
                cb(item);
                true
            }
            _ => false,
        }
    }

    fn activate(&self, stop: Stop) {
        match stop {
            Stop::Item(i) => self.navigate(i),
            Stop::Overflow => self.overflow_requested.set(true),
        }
    }

    fn route(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let hit = self.index_at(rect, event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                return EventResponse::Handled;
            }
            _ if self.items.is_empty() => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                self.focus = 0;
                return EventResponse::Handled;
            }
            _ => {}
        }
        let plan = self.plan(rect.width);
        self.focus = self.focus.min(plan.slots.len() - 1);
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                if previous != hit {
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
            // The middle button opens a link in a new tab (it gets no click).
            DomEventKind::PointerUp { button: 1, .. } if self.pressed.is_some() => {
                let stop = self
                    .pressed
                    .filter(|p| hit == Some(*p))
                    .and_then(|i| plan.slots.get(i));
                self.pressed = None;
                if let Some(&stop) = stop {
                    self.open_new(stop);
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                if let Some(i) = hit {
                    self.focus = i;
                }
                self.pressed = hit;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match hit {
                Some(i) => {
                    self.focus = i;
                    if let Some(&stop) = plan.slots.get(i) {
                        // Ctrl (Cmd) + click opens a link in a new tab.
                        if !(event.modifiers.ctrl && self.open_new(stop)) {
                            self.activate(stop);
                        }
                    }
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                let stop = if target == self.overflow_id {
                    Some(Stop::Overflow)
                } else {
                    self.item_ids
                        .iter()
                        .position(|id| *id == target)
                        .map(Stop::Item)
                };
                match stop.and_then(|s| plan.slots.iter().position(|x| *x == s)) {
                    Some(k) => {
                        self.focus = k;
                        if activate {
                            if let Some(&stop) = plan.slots.get(k) {
                                self.activate(stop);
                            }
                        }
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
            _ if is_activation_key(event) => {
                if let Some(&stop) = plan.slots.get(self.focus) {
                    self.activate(stop);
                }
                EventResponse::Consumed
            }
            _ => {
                // APG roving: a single Tab stop; arrows, Home and End move the focus.
                let mut roving = RovingFocus::horizontal(plan.slots.len()).with_index(self.focus);
                // In RTL the left arrow advances: swaps the horizontal arrows.
                let key =
                    key_code(event)
                        .and_then(KeyCode::from_vk)
                        .map(|key| match (self.rtl, key) {
                            (true, KeyCode::ArrowLeft) => KeyCode::ArrowRight,
                            (true, KeyCode::ArrowRight) => KeyCode::ArrowLeft,
                            (_, key) => key,
                        });
                match key.and_then(|key| roving.handle_key(key, |_| false)) {
                    Some(next) => {
                        self.focus = next;
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
        }
    }

    /// Virtual nodes of the visible links and the "…" button, which controls
    /// the open menu `link`.
    fn stop_nodes(&self, rect: LayoutRect, link: Option<MenuLink>) -> Vec<AccessibleNode> {
        let plan = self.plan(rect.width);
        let rects = self.slot_rects(rect, &plan);
        let last = self.items.len().saturating_sub(1);
        plan.slots
            .iter()
            .zip(rects)
            .filter_map(|(stop, r)| match *stop {
                Stop::Item(i) => {
                    let (Some(id), Some(item)) = (self.item_ids.get(i), self.items.get(i)) else {
                        return None;
                    };
                    let node = AccessibleNode::new(*id, AccessibilityRole::Link, r)
                        .within(rect)
                        .with_label(item.label.clone())
                        .with_focusable(true)
                        .with_link_url(item.href.clone().filter(|_| i != last));
                    Some(if i == last {
                        node.with_current(AccessibleCurrent::Page)
                    } else {
                        node
                    })
                }
                Stop::Overflow => Some(link_trigger(
                    AccessibleNode::new(
                        self.overflow_id,
                        AccessibilityRole::Button,
                        r.intersect(rect),
                    )
                    .with_label(self.strings.show_hidden_items)
                    .with_focusable(true),
                    link,
                )),
            })
            .collect()
    }
}

impl Widget for Crumbs {
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        self.cursor_over(rect, point.x, point.y)
    }
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.sync_style(ctx);
        let style = self.prepare(ctx);
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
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
        let plan = self.plan(rect.width);
        let rects = self.slot_rects(rect, &plan);
        let radius = [rect.height * 0.5; 4];
        for (i, (r, stop)) in rects
            .iter()
            .copied()
            .zip(plan.slots.iter().copied())
            .enumerate()
        {
            let (look, mix) = self.stop_look(theme, i, stop, rect.height, s.primary);
            // A stop has no container of its own: one is painted only when a
            // style gives it a fill or a border.
            let (border, border_width) = look.border.unwrap_or((none, 0.0));
            if look.fill.a() > 0 || border_width > 0.0 {
                let mut p = shape(r, inner, look.radii, look.fill, border, border_width);
                if look.is_raised() {
                    p = p.with_elevation(look.elevation);
                }
                out.push(p);
            }
            let opacity = mix.layer_opacity(
                self.stop_flags(i)
                    .opacity_with(false, &theme.state_layers()),
            );
            if opacity > 0.0 {
                let mut p = shape(r, inner, look.radii, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(look.content), opacity);
                out.push(p);
            }
        }
        // Focus-visible.
        if self.focused && iron_engine_core::core::interaction::focus_visible() {
            if let Some(r) = rects.get(self.focus).copied() {
                out.push(shape(r, inner, radius, none, s.primary, 2.0));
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
        let style = self.style();
        let inner = clip.intersect(rect);
        let plan = self.plan(rect.width);
        let rects = self.slot_rects(rect, &plan);
        let last = self.items.len().saturating_sub(1);
        for (at, (stop, r)) in plan
            .slots
            .iter()
            .copied()
            .zip(rects.iter().copied())
            .enumerate()
        {
            let stop_clip = inner.intersect(r);
            match stop {
                Stop::Item(i) => {
                    let Some(item) = self.items.get(i) else {
                        continue;
                    };
                    // The current page is not a link: text in on_surface.
                    let color = if i == last { s.on_surface } else { s.primary };
                    let color = self
                        .stop_look(theme, at, stop, rect.height, color)
                        .0
                        .content;
                    let mut x = r.x + self.metrics.components().breadcrumb.link_padding;
                    let label = if r.width + 0.5 < self.slot_width(stop, &style) {
                        let taken =
                            self.slot_width(stop, &style) - styled_text_width(&item.label, &style);
                        iron_engine_core::text::layout::ellipsize_weighted(
                            &item.label,
                            style.size,
                            style.weight,
                            r.width - taken,
                        )
                    } else {
                        item.label.clone()
                    };
                    if let Some(icon) = item.icon {
                        // RTL: the icon sits at the right of the label.
                        let icon_x = if self.rtl {
                            r.x + r.width
                                - self.metrics.components().breadcrumb.link_padding
                                - ICON as f32
                        } else {
                            x
                        };
                        out.push(TextDrawCommand::icon(
                            icon,
                            icon_x,
                            r.y + (r.height - ICON as f32) * 0.5,
                            ICON,
                            color.to_linear_f32_rgba(),
                            stop_clip.to_array(),
                        ));
                        if !self.rtl {
                            x += ICON as f32 + self.metrics.components().breadcrumb.icon_gap;
                        }
                    }
                    out.push(styled_label_command(&label, x, r, &style, color, stop_clip));
                }
                Stop::Overflow => {
                    let w = styled_text_width(OVERFLOW_TEXT, &style);
                    out.push(styled_label_command(
                        OVERFLOW_TEXT,
                        r.x + (r.width - w) * 0.5,
                        r,
                        &style,
                        self.stop_look(theme, at, stop, rect.height, s.primary)
                            .0
                            .content,
                        stop_clip,
                    ));
                }
            }
        }
        let separator = self.separator.to_string();
        let gap = self.gap_width(&style);
        let separator_width = styled_text_width(&separator, &style);
        for r in rects.iter().take(rects.len().saturating_sub(1)) {
            // The separator follows the slot in trail order: to its right in
            // LTR, to its left in RTL, the theme's separator gap away from it.
            let x = if self.rtl {
                r.x - self.metrics.components().breadcrumb.separator_gap - separator_width
            } else {
                r.x + r.width + self.metrics.components().breadcrumb.separator_gap
            };
            let slot = LayoutRect::new(x, r.y, gap, r.height);
            out.push(styled_label_command(
                &separator,
                slot.x,
                slot,
                &style,
                s.on_surface_variant,
                inner,
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.route(event, rect)
    }

    fn is_focusable(&self) -> bool {
        !self.items.is_empty()
    }

    fn tick(&mut self, _dt: f32) -> bool {
        false
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let plan = self.plan(rect.width);
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Navigation, rect)
            .with_label(
                self.label
                    .clone()
                    .unwrap_or_else(|| self.strings.breadcrumb_nav.to_string()),
            )
            .with_focusable(self.is_focusable())
            .with_focused(self.focused);
        node.active_descendant = plan.slots.get(self.focus).map(|s| self.stop_id(*s));
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        self.stop_nodes(rect, None)
    }
}

/// Breadcrumb trail: links, separators, collapse with "…" and a menu of the hidden ones.
///
/// ```ignore
/// let trail = Md3Breadcrumb::new(vec![
///     BreadcrumbItem::new("Home"),
///     BreadcrumbItem::new("Projects"),
///     BreadcrumbItem::new("Detail"),
/// ])
/// .with_on_navigate(|i| println!("go to {i}"));
/// ```
pub struct Md3Breadcrumb {
    host: PopupHost<Crumbs, Md3ContextMenu>,
    /// Ids of the menu items, by position (one per trail item).
    menu_ids: Vec<WidgetId>,
    /// Virtual ids of the nodes without an id in `menu_ids` (e.g. `Menu` nodes).
    level_ids: MenuIds,
    retained: Retained,
    label_bind: Option<Bind<String>>,
}

impl std::fmt::Debug for Md3Breadcrumb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Breadcrumb")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

impl Md3Breadcrumb {
    /// Creates the trail with the given items.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(items: Vec<BreadcrumbItem>) -> Self {
        let item_ids = items.iter().map(|_| WidgetId::next()).collect();
        let menu_ids = items.iter().map(|_| WidgetId::next()).collect();
        let crumbs = Crumbs {
            metrics: Default::default(),
            id: WidgetId::next(),
            items,
            item_ids,
            overflow_id: WidgetId::next(),
            separator: DEFAULT_SEPARATOR,
            max_visible: DEFAULT_MAX_VISIBLE,
            focus: 0,
            focused: false,
            hovered: None,
            pressed: None,
            on_navigate: None,
            on_open_new: None,
            overflow_requested: Cell::new(false),
            rtl: false,
            strings: UiStrings::of(Locale::default()),
            label: None,
            plan_memo: RefCell::new(None),
            style_override: StyleOverride::NONE,
            fade: ItemFade::default(),
        };
        Self {
            host: PopupHost::new(crumbs, Md3ContextMenu::new(Vec::new())),
            menu_ids,
            level_ids: MenuIds::default(),
            retained: Retained::new(),
            label_bind: None,
        }
    }

    /// Explicit changes over the theme's `Breadcrumb` slot for the stops of
    /// this trail.
    pub fn style(&self) -> &StyleOverride {
        &self.host.anchor().style_override
    }

    /// Per-instance style of the stops: what it sets replaces the theme's
    /// value for this trail only; the rest follows the theme.
    #[must_use]
    pub fn with_style(mut self, style: StyleOverride) -> Self {
        self.host.anchor_mut().style_override = style;
        self
    }

    /// Changes the per-instance style of the stops and repaints, only if it
    /// changed.
    pub fn set_style(&mut self, style: StyleOverride) {
        if self.host.anchor().style_override != style {
            self.host.anchor_mut().style_override = style;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// The trail's accessible name (default: the locale's
    /// "breadcrumb" text). Two trails on one screen need a name each, so a
    /// screen reader tells the landmarks apart. Accepts a fixed text or a
    /// signal.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.host.anchor_mut().label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Items visible before collapsing (default 4).
    pub fn with_max_visible(mut self, max_visible: usize) -> Self {
        self.host.anchor_mut().max_visible = max_visible.max(1);
        self
    }

    /// Separator between items (default `›`).
    pub fn with_separator(mut self, separator: char) -> Self {
        self.host.anchor_mut().separator = separator;
        self
    }

    /// Called with the index of the chosen item (link or menu). The current page,
    /// which is the last item, does not fire.
    pub fn with_on_navigate(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.host.anchor_mut().on_navigate = Some(Rc::new(callback));
        self
    }

    /// Called with the index of an item that has an address
    /// ([`BreadcrumbItem::with_href`]) when it is Ctrl+clicked (Cmd on
    /// macOS) or middle-clicked: the app opens it in a new tab or window.
    /// Without it, Ctrl+click navigates as a plain click.
    pub fn with_on_open_in_new_tab(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.host.anchor_mut().on_open_new = Some(Rc::new(callback));
        self
    }

    /// Items of the trail.
    pub fn items(&self) -> &[BreadcrumbItem] {
        &self.host.anchor().items
    }

    /// Visible stops for `width`, in order: `Some(i)` is item `i`, `None`
    /// is the "…" button.
    pub fn visible(&self, width: f32) -> Vec<Option<usize>> {
        self.host
            .anchor()
            .plan(width)
            .slots
            .iter()
            .map(|s| match s {
                Stop::Item(i) => Some(*i),
                Stop::Overflow => None,
            })
            .collect()
    }

    /// Items that go to the "…" menu for `width`.
    pub fn hidden(&self, width: f32) -> Vec<usize> {
        self.host.anchor().hidden(width)
    }

    /// Whether the menu of hidden items is open.
    pub fn is_menu_open(&self) -> bool {
        self.host.is_open()
    }

    /// Rectangle of the "…" button for the widget's `rect`.
    /// Id of the overflow menu's node at the key `k`: the hidden items keep
    /// their own ids, the rest (the `Menu` node) come from `level_ids`.
    fn menu_node_id(&self, k: &[usize]) -> WidgetId {
        match k {
            [i] => self
                .menu_ids
                .get(*i)
                .copied()
                .unwrap_or_else(|| self.level_ids.id(k)),
            _ => self.level_ids.id(k),
        }
    }

    /// The link of the "…" button to the open overflow menu.
    fn menu_link(&self) -> Option<MenuLink> {
        self.host.is_open().then(|| {
            self.host
                .popup()
                .menu_link(&mut |k: &[usize]| self.menu_node_id(k))
        })
    }

    fn overflow_at(&self, rect: LayoutRect) -> LayoutRect {
        self.host.anchor().overflow_rect(rect)
    }

    /// Opens the menu with the hidden items for the width of `rect`.
    fn open_overflow(&mut self, rect: LayoutRect) {
        let hidden = self.host.anchor().hidden(rect.width);
        let items: Vec<Md3MenuItem> = hidden
            .iter()
            .filter_map(|i| {
                self.host
                    .anchor()
                    .items
                    .get(*i)
                    .map(|item| Md3MenuItem::new(i.to_string(), item.label.clone()))
            })
            .collect();
        let menu = self.host.popup_mut();
        menu.set_items(items);
        menu.set_selected_id(None);
        self.host.open();
        // After opening: `show` clears the highlight. The first item is lit
        // for the keyboard (Enter picks, arrows move).
        let menu = self.host.popup_mut();
        let first = (!menu.items().is_empty()).then_some(0);
        menu.set_hovered_index(first);
    }

    /// Item chosen in the menu: closes and navigates.
    fn notify_selection(&mut self) {
        if self.host.is_open() {
            return;
        }
        if let Some(id) = self.host.popup_mut().take_selected() {
            if let Ok(item) = id.parse::<usize>() {
                self.host.anchor().navigate(item);
            }
        }
    }
}

impl Widget for Md3Breadcrumb {
    fn requires_ordered_paint(&self) -> bool {
        self.host.visible()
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
        !self.retained.flags().needs_tick() && !self.host.reveal_pending()
    }

    /// The menu is painted on the overlay layer and follows the reveal fade: while
    /// it is visible the paint is made again.
    fn retains_paint(&self) -> bool {
        !self.host.visible()
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.host.set_reveal_reduced_motion(reduced);
        self.host.anchor_mut().fade.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.host.anchor_mut().label = Some(label);
        }
        let fading = self.host.anchor_mut().tick_style(dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.host.tick_reveal(dt)
            | iron_engine_core::core::widget::tick_child(self.host.anchor_mut(), dt)
            | fading
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
        for child in self.children_mut() {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.host
            .ordered_popup_paint_themed(clip, theme, primitives, text, overlay, out);
    }

    fn has_open_popup(&self) -> bool {
        self.host.is_open()
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn id(&self) -> WidgetId {
        self.host.anchor().id()
    }

    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        self.host.anchor().cursor_at(point, rect)
    }

    fn is_focusable(&self) -> bool {
        self.host.anchor().is_focusable()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        self.host.anchor().focus_ring(rect, theme)
    }

    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> NodeId {
        let was_open = self.host.is_open();
        self.host.service_carry();
        if self.host.is_open() != was_open {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
        self.host.popup_mut().set_ui_metrics(c.ui_metrics);
        self.host.set_glass(c.is_glass(md3_design::StyleSlot::Menu));
        if let Some(reduced) = e.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        if self.host.anchor_mut().sync_style(c) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let style = self.host.anchor_mut().prepare(c);
        if let Some(node) = self.retained.recall(e, c, &style, 0) {
            return node;
        }
        let start = e.slot_cursor();
        let node = e
            .create_flex_node(&style, c)
            .unwrap_or_else(|_| e.fallback_leaf_node());
        self.retained.record(e, start, node, c, &style, 0)
    }

    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.host.anchor().render(r, c, t, o);
    }

    fn render_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<TextDrawCommand>,
    ) {
        self.host.anchor().render_text(r, c, t, o);
    }

    fn render_overlay(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let ov = self.overflow_at(r);
        self.host.paint_popup(ov, c, t, o);
    }

    fn render_overlay_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<TextDrawCommand>,
    ) {
        let ov = self.overflow_at(r);
        self.host.paint_popup_text(ov, c, t, o);
    }

    fn collect_overlay_hit_boxes(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        let ov = self.overflow_at(r);
        self.host.popup_hit_boxes(ov, c, hits);
    }

    fn handle_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        // Hover, focus, press and the menu live in the anchor and the host.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        // Menu item, through the accessibility tree.
        if let DomEventKind::AccessibilityItem { target, activate } = e.kind {
            if let Some(j) = self.menu_ids.iter().position(|id| *id == target) {
                if !self.host.is_open() {
                    return EventResponse::Ignored;
                }
                let Some(item) = self
                    .host
                    .popup()
                    .items()
                    .get(j)
                    .and_then(|it| it.id.parse::<usize>().ok())
                else {
                    return EventResponse::Ignored;
                };
                if activate {
                    self.host.close();
                    self.host.anchor().navigate(item);
                } else {
                    self.host.popup_mut().set_hovered_index(Some(j));
                }
                return EventResponse::Consumed;
            }
        }
        let ov = self.overflow_at(r);
        if matches!(e.kind, DomEventKind::Blur) {
            self.host.close();
        }
        // With the menu open, the "…" button toggles: the click closes it and the gesture
        // does not reach the menu.
        if self.host.is_open() && ov.contains_point(e.client_x, e.client_y) {
            match e.kind {
                DomEventKind::PointerDown { .. } => return EventResponse::Consumed,
                DomEventKind::Click => {
                    self.host.close();
                    return EventResponse::Consumed;
                }
                _ => {}
            }
        }
        let response = self.host.route_event(e, r);
        if self.host.anchor().overflow_requested.replace(false) && !self.host.is_open() {
            self.open_overflow(r);
        }
        self.notify_selection();
        response
    }

    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        // The trail keeps the focus while the menu is open: it points to the
        // lit item, not to the "…" button.
        let node = self.host.anchor().accessibility_node(r)?;
        Some(match self.menu_link() {
            Some(link) => link.lead_focus(node),
            None => node,
        })
    }

    fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
        let link = self.menu_link();
        let mut nodes = self.host.anchor().stop_nodes(r, link);
        if link.is_some() {
            let ov = self.overflow_at(r);
            let menu = self.host.placed(ov, self.host.viewport());
            menu.push_menu_nodes(
                self.host.anchor().strings.show_hidden_items,
                &mut |k| self.menu_node_id(k),
                &mut nodes,
            );
        }
        nodes
    }
}
