//! Anchored menu composition. Layout reserves only the trigger; the menu uses the overlay layer.
use super::menu::{Md3ContextMenu, Md3MenuItem, Md3Tooltip};
use super::menu_cascade::{MenuIds, MENU_NODE};
use crate::actions::{ButtonVariant, Md3Button};
use crate::popup_host::PopupHost;
use crate::prelude::*;
use crate::widget_kit::menu_nodes::{link_trigger, MenuNodes as _};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::{
    core::{
        accessibility::{AccessibilityRole, AccessibleNode},
        dirty::{Dirty, DirtyFlags},
        interaction::WidgetHitBox,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
};
use std::{collections::HashMap, rc::Rc};
type SelectionCallback = dyn Fn(&str);

/// UI-thread menu trigger with keyboard navigation, light dismiss and selection callback.
/// The overlay stays inside the window viewport and can escape ancestor clipping.
/// Tall menus scroll inside the viewport by wheel or keyboard. Items built with
/// `Md3MenuItem::with_submenu` open submenus (Right/Left, Enter, click, hover).
///
/// Internally a `PopupHost<Md3Button, Md3ContextMenu>`: placement
/// (`Anchored::MENU`), overlay paint, hit boxes, fade and Escape come from the
/// host; the public API did not change.
pub struct Md3MenuButton {
    metrics: UiMetrics,
    host: PopupHost<Md3Button, Md3ContextMenu>,
    on_selected: Option<Rc<SelectionCallback>>,
    tooltip: Option<Md3Tooltip>,
    /// Accessible name when the visible label is not enough (a symbol).
    accessible_label: Option<String>,
    focused: bool,
    semantic_ids: Vec<WidgetId>,
    /// Virtual ids of the items of each submenu, by path of
    /// open indices. Allocated once and reused when reopening.
    submenu_ids: std::cell::RefCell<HashMap<Vec<usize>, Vec<WidgetId>>>,
    /// Virtual ids of the level nodes (`Menu` of the submenus) and of any
    /// item without a stable id in the maps above.
    level_ids: MenuIds,
    /// `Menu` node that contains the items when the menu is open.
    menu_id: WidgetId,
    /// A press this widget handled whose release has not arrived yet (etapa
    /// 15): the release completes that gesture even when nothing is left to
    /// change (a light dismiss closes the menu on the press).
    press_owned: bool,
}
impl std::fmt::Debug for Md3MenuButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3MenuButton")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}
impl Md3MenuButton {
    /// Fixed id (for example `WidgetId::from_key`) of the button: an
    /// app that rebuilds it keeps the focus and the open menu.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.host.anchor_mut().id = id;
        self
    }

    /// Explicit changes over the theme's `Button` slot of the trigger
    /// (corner, fill, border, material, elevation). The focus ring follows
    /// the same corners. The open menu follows the theme's `Menu` slot.
    pub fn style(&self) -> &crate::widget_kit::style::StyleOverride {
        self.host.anchor().style()
    }

    /// Per-instance style of the trigger: what it sets replaces the theme's
    /// value for this button only; the rest follows the theme.
    #[must_use]
    pub fn with_style(mut self, style: crate::widget_kit::style::StyleOverride) -> Self {
        self.host.anchor_mut().set_style(style);
        self
    }

    /// Changes the per-instance style of the trigger and repaints, only if
    /// it changed (the trigger marks itself).
    pub fn set_style(&mut self, style: crate::widget_kit::style::StyleOverride) {
        self.host.anchor_mut().set_style(style);
    }

    /// Creates a menu button with the given label and items.
    /// ```
    /// use iron_controls::menus::menu::Md3MenuItem;
    /// use iron_controls::menus::menu_button::Md3MenuButton;
    ///
    /// let menu = Md3MenuButton::new(
    ///     "Edit",
    ///     vec![Md3MenuItem::new("copy", "Copy"), Md3MenuItem::new("paste", "Paste")],
    /// );
    /// # let _ = menu;
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>, items: Vec<Md3MenuItem>) -> Self {
        let semantic_ids = items.iter().map(|_| WidgetId::next()).collect();
        Self {
            metrics: Default::default(),
            host: PopupHost::new(
                Md3Button::new(label.into(), ButtonVariant::Filled),
                Md3ContextMenu::new(items),
            ),
            on_selected: None,
            tooltip: None,
            accessible_label: None,
            focused: false,
            semantic_ids,
            submenu_ids: std::cell::RefCell::new(HashMap::new()),
            level_ids: MenuIds::default(),
            menu_id: WidgetId::next(),
            press_owned: false,
        }
    }
    /// Sets the callback fired with the selected item id.
    pub fn with_on_selected(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_selected = Some(Rc::new(callback));
        self
    }
    /// Sets the tooltip text.
    pub fn with_tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(Md3Tooltip::new(text));
        self
    }
    /// Own accessible name (for example, when the label is a symbol
    /// such as "⋮").
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
    /// An icon before the label of the button: an SVG path
    /// (`Md3IconPaths::*`) or a Material Symbol name (`"dashboard"`).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.host.anchor_mut().set_icon_path(Some(icon));
        self
    }
    /// An icon after the label of the button, such as the arrow that
    /// says it opens a menu.
    pub fn with_trailing_icon(mut self, icon: &'static str) -> Self {
        self.host.anchor_mut().set_trailing_icon(Some(icon));
        self
    }
    /// Sets the button variant.
    pub fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.host.anchor_mut().set_variant(variant);
        self
    }
    /// Enables or disables the animated reveal of the menu.
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.host.set_animated_reveal(enabled);
        self
    }
    /// Lets the menu leave the window when it does not fit (an OS
    /// popup window where the host supports it; Windows first). Off by default.
    pub fn with_os_windows(mut self, on: bool) -> Self {
        self.host.set_os_windows(on);
        self
    }
    /// The OS popup window holding the menu now, if any.
    pub fn os_popup_window(&self) -> Option<iron_engine_core::core::popup_window::PopupWindowId> {
        self.host.os_window()
    }
    fn visible(&self) -> bool {
        self.host.visible()
    }
    /// Sets whether the button is disabled.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.host.anchor_mut().set_disabled(disabled);
        self
    }
    /// Whether the menu is open.
    pub fn is_open(&self) -> bool {
        self.host.is_open()
    }

    /// Opacity of the open/close fade of the menu (0 closed, 1 fully
    /// shown); animated by default, instant with `with_animated_reveal(false)`.
    pub fn reveal_value(&self) -> f32 {
        self.host.reveal_value()
    }
    /// Identifier of the selected item, if any.
    pub fn selected_id(&self) -> Option<&str> {
        self.menu().selected_id()
    }
    /// Closes the menu.
    pub fn dismiss(&mut self) {
        self.host.close();
        // The fade-out needs `tick`.
        self.button().mark_dirty(Dirty::PAINT);
    }
    fn menu(&self) -> &Md3ContextMenu {
        self.host.popup()
    }
    fn button(&self) -> &Md3Button {
        self.host.anchor()
    }
    /// Current overlay geometry, useful for integration tests and host diagnostics.
    // The placement rule is Anchored::MENU,
    // applied by Md3ContextMenu::place_in.
    pub fn menu_bounds(&self, anchor: LayoutRect, viewport: LayoutRect) -> LayoutRect {
        self.host
            .with_placed(anchor, viewport, |menu| menu.bounds())
    }
    fn tip(&self, anchor: LayoutRect, clip: LayoutRect) -> Option<Md3Tooltip> {
        let mut tip = self.tooltip.clone()?.with_max_width(clip.width);
        if self.menu().is_open() || !(self.button().is_hovered() || self.focused) {
            return None;
        }
        let b = tip.bounds();
        tip.show_at(
            anchor
                .x
                .clamp(clip.x, (clip.x + clip.width - b.width).max(clip.x)),
            (anchor.y + anchor.height + 4.0).min((clip.y + clip.height - b.height).max(clip.y)),
        );
        Some(tip)
    }
    fn notify_selection(&self) {
        if !self.menu().is_open() {
            if let Some(id) = self.menu().selected_id() {
                if let Some(cb) = &self.on_selected {
                    cb(id);
                }
            }
        }
    }
    /// Event routing of the trigger and its menu; `handle_event` adds the
    /// press/release bookkeeping.
    fn route_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        // Overlay hit boxes cover the window for light dismiss, but the trigger
        // geometry stays its own layout box, including on PointerDown.
        let r = self.host.event_anchor(r);
        if !self.is_focusable() {
            return EventResponse::Ignored;
        }
        match e.kind {
            DomEventKind::AccessibilityItem { target, activate } => {
                if !self.menu().is_open() {
                    return EventResponse::Ignored;
                }
                let Some(i) = self.semantic_ids.iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                let Some(item) = self.menu().items().get(i) else {
                    return EventResponse::Ignored;
                };
                if item.is_disabled {
                    return EventResponse::Ignored;
                }
                self.host.place(r);
                let menu = self.host.popup_mut();
                menu.set_hovered_index(Some(i));
                menu.reveal_hovered();
                if activate {
                    let Some(id) = menu.items().get(i).map(|item| item.id.clone()) else {
                        return EventResponse::Ignored;
                    };
                    if menu.open_submenu(i, true) {
                        return EventResponse::Consumed;
                    }
                    menu.set_selected_id(Some(id.clone()));
                    self.host.close();
                    if let Some(cb) = &self.on_selected {
                        cb(&id);
                    }
                }
                return EventResponse::Consumed;
            }
            DomEventKind::Focus => {
                self.focused = true;
                self.host.set_focused(true);
                return EventResponse::Handled;
            }
            DomEventKind::Blur | DomEventKind::PointerCancel => {
                self.focused = self.focused && !matches!(e.kind, DomEventKind::Blur);
                self.host.set_focused(self.focused);
                self.host.close();
                self.host.anchor_mut().handle_event(e, r);
                return EventResponse::Handled;
            }
            _ => {}
        }
        let activation =
            matches!(e.kind, DomEventKind::Click) && r.contains_point(e.client_x, e.client_y);
        // A held Enter or Space opens the menu once (its repeats,
        // with the menu closed by a pick, do not open it again).
        let key = crate::widget_kit::expressive_support::activation_key(e);
        let keyboard_open = !self.menu().is_open()
            && (key == crate::widget_kit::expressive_support::ActivationKey::Press
                || matches!(
                    e.kind,
                    DomEventKind::KeyDown {
                        key_code: vk::ArrowUp | vk::ArrowDown,
                        ..
                    }
                ));
        if !self.menu().is_open()
            && key == crate::widget_kit::expressive_support::ActivationKey::Repeat
        {
            return EventResponse::Consumed;
        }
        if activation || keyboard_open {
            if self.menu().is_open() {
                self.host.close();
            } else {
                self.host.popup_mut().set_x(r.x);
                self.host.popup_mut().set_y(r.y + r.height + 4.0);
                self.host.open();
                if keyboard_open {
                    // The first item that takes focus (a separator
                    // does not), or the last one for ArrowUp (APG menu
                    // button).
                    let up = matches!(
                        e.kind,
                        DomEventKind::KeyDown {
                            key_code: vk::ArrowUp,
                            ..
                        }
                    );
                    let menu = self.host.popup_mut();
                    let focusable = crate::menus::menu_nav::focusable;
                    let first = if up {
                        menu.items().iter().rposition(focusable)
                    } else {
                        menu.items().iter().position(focusable)
                    };
                    menu.set_hovered_index(first);
                }
            }
            return EventResponse::Consumed;
        }
        if self.menu().is_open() {
            // Let the trigger complete down/up before toggling on Click.
            if matches!(e.kind, DomEventKind::PointerDown { .. })
                && r.contains_point(e.client_x, e.client_y)
            {
                return EventResponse::Consumed;
            }
            let response = self.host.route_event(e, r);
            self.notify_selection();
            return response;
        }
        self.host.anchor_mut().handle_event(e, r)
    }
}
impl Widget for Md3MenuButton {
    iron_engine_core::delegate_widget! {
        host;
        // Retained layout and idle `tick` borrowed from the trigger button: the
        // layout is only the trigger's (the menu lives in the overlay layer).
        // Every handled event and every close marks the trigger, so opening
        // or closing wakes the fade's `tick`. The base paint (the trigger) is
        // retained; the open menu, which changes through events that do not
        // always pass through the trigger, is painted in the overlay layer,
        // which is not retained.
        fn dirty_flags(&self) -> Option<&DirtyFlags> {
            self.button().dirty_flags()
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.button().layout_clean()
        }
        /// The base paint (the button and its focus ring) is
        /// retained like the button's: focus comes through the events, which
        /// mark the button; the open menu is painted on the overlay, which is
        /// not retained. It was repainted every frame.
        fn retains_paint(&self) -> bool {
            self.button().retains_paint()
        }
        fn tick_idle(&self) -> bool {
            self.button().tick_idle() && !self.host.reveal_pending()
        }
        fn requires_ordered_paint(&self) -> bool {
            self.visible()
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.host.anchor_mut().set_reduced_motion(reduced);
            self.host.set_reveal_reduced_motion(reduced);
        }
        fn tick(&mut self, dt: f32) -> bool {
            // The host also advances the style by state of the menu rows:
            // the open menu is painted on the overlay, which is not
            // retained, so the frames it asks for are enough.
            self.host.tick_reveal(dt) | self.host.anchor_mut().tick(dt)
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
            self.menu().is_open()
        }
        fn overlay_uses_window_viewport(&self) -> bool {
            true
        }
        fn is_focusable(&self) -> bool {
            !self.button().is_disabled() && !self.menu().items().is_empty()
        }

        fn focus_ring(&self, rect: LayoutRect, theme: &iron_engine_core::core::theme::ThemeManager) -> iron_engine_core::core::widget::FocusRing {
            // The engine's ring, on the corners the button is painted with.
            self.button().focus_ring(rect, theme)
        }
        fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
            self.host.service_carry();
            self.metrics = c.ui_metrics;
            self.host.popup_mut().set_ui_metrics(c.ui_metrics);
            self.host.popup_mut().sync_rows(c);
            self.host.set_glass(c.is_glass(md3_design::StyleSlot::Menu));
            if let Some(tip) = &mut self.tooltip {
                tip.set_ui_metrics(c.ui_metrics);
            }
            if let Some(reduced) = e.reduced_motion {
                self.set_reduced_motion(reduced);
            }
            self.host.anchor_mut().laid_out(e, c)
        }
        fn render(
            &self,
            r: LayoutRect,
            c: LayoutRect,
            t: &ThemeManager,
            o: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.button().render(r, c, t, o);
        }
        fn render_text(
            &self,
            r: LayoutRect,
            c: LayoutRect,
            t: &ThemeManager,
            o: &mut Vec<TextDrawCommand>,
        ) {
            self.button().render_text(r, c, t, o);
        }
        fn render_overlay(
            &self,
            r: LayoutRect,
            c: LayoutRect,
            t: &ThemeManager,
            o: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.host.paint_popup(r, c, t, o);
            if let Some(tip) = self.tip(r, c) {
                tip.render(tip.bounds(), c, t, o);
            }
        }
        fn render_overlay_text(
            &self,
            r: LayoutRect,
            c: LayoutRect,
            t: &ThemeManager,
            o: &mut Vec<TextDrawCommand>,
        ) {
            self.host.paint_popup_text(r, c, t, o);
            if let Some(tip) = self.tip(r, c) {
                tip.render_text(tip.bounds(), c, t, o);
            }
        }
        fn collect_overlay_hit_boxes(
            &self,
            r: LayoutRect,
            c: LayoutRect,
            hits: &mut Vec<WidgetHitBox>,
            _: &mut LayoutBoxes,
        ) {
            self.host.popup_hit_boxes(r, c, hits);
        }
        fn handle_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
            let response = self.route_event(e, r);
            if response != EventResponse::Ignored {
                self.button().mark_dirty(Dirty::PAINT);
            }
            match e.kind {
                DomEventKind::PointerDown { .. } => {
                    self.press_owned = response != EventResponse::Ignored;
                    response
                }
                DomEventKind::PointerUp { .. } if std::mem::take(&mut self.press_owned) => {
                    response.merge(EventResponse::Handled)
                }
                DomEventKind::PointerCancel | DomEventKind::Blur => {
                    self.press_owned = false;
                    response
                }
                _ => response,
            }
        }
        fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
            let menu = self.menu();
            let mut node = AccessibleNode::new(self.id(), AccessibilityRole::Button, r)
                .with_label(
                    self.accessible_label
                        .as_deref()
                        .unwrap_or(self.button().label()),
                )
                .with_value(if menu.is_open() {
                    "expanded"
                } else {
                    "collapsed"
                })
                .with_focusable(self.is_focusable())
                .with_focused(self.focused)
                .with_disabled(self.button().is_disabled());
            // The button controls its open menu (`aria-controls`) and, as it
            // keeps the focus, points to the deepest lit item.
            let link = menu.is_open().then(|| {
                // Ensure the ids of the open submenus before mapping the keys.
                self.open_chain(menu);
                menu.menu_link(&mut |k| self.tree_id(k))
            });
            node = link_trigger(node, link);
            node.active_descendant = link.and_then(|l| l.active_descendant);
            // The tooltip describes the button, unless it only
            // repeats the name.
            if let Some(tip) = &self.tooltip {
                if node.label.as_deref() != Some(tip.text()) {
                    node = node.with_description(Some(tip.text().to_string()));
                }
            }
            Some(node)
        }
        fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
            if !self.menu().is_open() {
                return Vec::new();
            }
            // The placed menu by reference, not a copy.
            // The APG menu button: the `Menu` the button controls, with the
            // items (and each open submenu beside the item that opens it)
            // nested inside it.
            self.host.with_placed(r, self.host.viewport(), |menu| {
                let mut nodes = Vec::new();
                // Ensure the ids of the open submenus before mapping the keys.
                self.open_chain(menu);
                let mut id_of = |k: &[usize]| self.tree_id(k);
                let label = self
                    .accessible_label
                    .as_deref()
                    .unwrap_or(self.button().label());
                menu.push_menu_nodes(label, &mut id_of, &mut nodes);
                nodes
            })
        }
    }
}

impl Md3MenuButton {
    /// Virtual id of a `push_menu_nodes` key: the root `Menu` is `menu_id`
    /// (the one the button controls), root-level items
    /// use `semantic_ids`, submenu items use `submenu_ids`, and the rest
    /// (submenu `Menu` nodes) use `level_ids`.
    fn tree_id(&self, k: &[usize]) -> WidgetId {
        let from_map = match k {
            [MENU_NODE] => Some(self.menu_id),
            [i] => self.semantic_ids.get(*i).copied(),
            [parent @ .., i] if parent.last() != Some(&MENU_NODE) && *i != MENU_NODE => self
                .submenu_ids
                .borrow()
                .get(parent)
                .and_then(|ids| ids.get(*i).copied()),
            _ => None,
        };
        from_map.unwrap_or_else(|| self.level_ids.id(k))
    }

    /// Open submenus, from shallowest to deepest, each with the stable ids
    /// of its items. The ids are indexed by the index path
    /// to the submenu, so changing a sibling or reopening does not change them.
    fn open_chain<'a>(&self, menu: &'a Md3ContextMenu) -> Vec<(&'a Md3ContextMenu, Vec<WidgetId>)> {
        let mut ids = self.submenu_ids.borrow_mut();
        let mut path = Vec::new();
        let mut out = Vec::new();
        let mut level = menu.open_submenu_ref();
        while let Some((index, sub)) = level {
            path.push(index);
            let entry = ids.entry(path.clone()).or_default();
            while entry.len() < sub.items().len() {
                entry.push(WidgetId::next());
            }
            out.push((sub, entry.clone()));
            level = sub.open_submenu_ref();
        }
        out
    }
}
