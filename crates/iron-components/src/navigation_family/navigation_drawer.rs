//! # Material 3 Expressive navigation drawer
//!
//! `Md3NavigationDrawer` has two variants:
//!
//! * **Standard**: 360 dp panel that takes up space in the layout, `surface`
//!   container, square corners.
//! * **Modal**: takes up no space; opens over the window through a
//!   [`DrawerController`], with a 32 % scrim, a `surface_container_low` panel
//!   with large corners (16 dp) on the end side and a spring slide. Escape,
//!   a click on the scrim and choosing a destination close it; keyboard focus stays
//!   trapped in the drawer while open (focus scope) and returns to the previous
//!   element on close.
//!
//! Destinations of 56 dp with a 336 x 56 dp indicator (panel width minus 12
//! dp on each side), a 24 dp icon 16 dp inside the indicator and a Label
//! Large label 12 dp after the icon (`ComponentMetrics::navigation`). `DrawerEntry`
//! also accepts section titles and dividers. `Navigation` role; the open modal
//! still announces `expanded`. The modal drawer must sit at the root of the
//! window (outside scrollable areas): its 1 dp anchor must be visible
//! for the overlay to exist.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::motion::SpringPreset;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::animation::InteractiveTransition;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::core::{graph::Signal, reactive::WidgetWakeBinding};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::navigation_family::navigation_support::{ItemGeometry, NavCore, NavDestination};
use iron_controls::badge::BadgeContent;
use iron_controls::widget_kit::expressive_support::{
    is_activation_key, key_code, shape, styled_label_command, styled_text_width, KEY_DOWN, KEY_UP,
};

/// Opens and closes a modal drawer; cloneable and shareable with the rest of the UI.
#[derive(Debug, Clone)]
pub struct DrawerController(Signal<bool>);

impl Default for DrawerController {
    fn default() -> Self {
        Self(Signal::new(false))
    }
}

impl DrawerController {
    /// Creates a closed controller.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens the modal drawer.
    pub fn open(&self) {
        self.0.set_if_changed(true);
    }

    /// Closes the modal drawer.
    pub fn close(&self) {
        self.0.set_if_changed(false);
    }

    /// Toggles between open and closed.
    pub fn toggle(&self) {
        let open = self.is_open();
        self.0.set_if_changed(!open);
    }

    /// Whether the drawer is open.
    pub fn is_open(&self) -> bool {
        self.0.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Drawer variant: permanent or modal.
pub enum DrawerVariant {
    #[default]
    /// Permanent drawer, which takes up space in the layout (default).
    Standard,
    /// Modal drawer, overlaid on the interface and controlled by `DrawerController`.
    Modal,
}

/// Drawer row.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawerEntry {
    /// Navigation destination.
    Destination(NavDestination),
    /// Section title.
    Header(String),
    /// Divider between sections.
    Divider,
}

/// Navigation drawer.
pub struct Md3NavigationDrawer {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    /// Open order among modals: the last opened is on top.
    stamp: iron_engine_core::core::modal_order::ModalStamp,
    /// Asked before the modal drawer closes itself (Escape, Back, a click
    /// outside): `false` keeps it open.
    confirm: Option<std::rc::Rc<dyn Fn() -> bool>>,
    metrics: UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    core: NavCore,
    entries: Vec<DrawerEntry>,
    variant: DrawerVariant,
    controller: DrawerController,
    reveal: InteractiveTransition,
    wake_binding: WidgetWakeBinding,
    viewport: Cell<LayoutRect>,
    close_on_select: bool,
    was_open: bool,
    /// Retained layout. The open state comes from an external `Signal`:
    /// idleness checks the last seen state (`was_open`).
    retained: Retained,
    /// Text direction of the last layout. In RTL the entries are
    /// mirrored and the modal panel anchors (and slides) from the right edge.
    rtl: bool,
    /// Drag in progress on the modal panel: initial x and whether it already passed the slop.
    drag: Option<(f32, bool)>,
    /// How far the panel was dragged toward the edge it came from, in dp.
    drag_offset: f32,
    /// Visible fraction at the moment a drag closed the drawer: the
    /// exit animation continues from there, without jumping back.
    close_scale: f32,
    /// A drag has just been released: the click that comes with it does not pick an item.
    suppress_click: bool,
    /// Close button (X) at the top of the modal panel (default: no).
    close_button: bool,
    /// Required decision: the user does not close the drawer.
    required: bool,
    /// Id of the X for accessibility.
    close_id: WidgetId,
}

/// Slop before a drag on the panel starts moving it, in dp.
const DRAWER_DRAG_SLOP: f32 = 8.0;
/// Fraction of the width that, when dragged, closes the drawer on release.
const DRAWER_CLOSE_FRACTION: f32 = 0.3;

impl std::fmt::Debug for Md3NavigationDrawer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3NavigationDrawer")
            .field("id", &self.id)
            .field("name", &self.core.name)
            .field("variant", &self.variant)
            .field("selected", &self.core.selected)
            .finish_non_exhaustive()
    }
}

impl Md3NavigationDrawer {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn build(
        name: impl Into<String>,
        entries: Vec<DrawerEntry>,
        variant: DrawerVariant,
        controller: DrawerController,
    ) -> Self {
        let mut destinations = Vec::new();
        for e in &entries {
            if let DrawerEntry::Destination(d) = e {
                destinations.push(d.clone());
            }
        }
        Self {
            motion_seen: Default::default(),
            stamp: iron_engine_core::core::modal_order::ModalStamp::new(),
            confirm: None,
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            core: NavCore::new(name, destinations),
            entries,
            variant,
            controller,
            reveal: InteractiveTransition::new(0.0, SpringPreset::DefaultSpatial),
            wake_binding: WidgetWakeBinding::default(),
            viewport: Cell::new(LayoutRect::default()),
            close_on_select: true,
            was_open: false,
            retained: Retained::new(),
            rtl: false,
            drag: None,
            drag_offset: 0.0,
            close_scale: 1.0,
            suppress_click: false,
            close_button: false,
            required: false,
            close_id: WidgetId::next(),
        }
    }

    /// Permanent drawer that takes up space in the layout.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn standard(name: impl Into<String>, entries: Vec<DrawerEntry>) -> Self {
        Self::build(
            name,
            entries,
            DrawerVariant::Standard,
            DrawerController::new(),
        )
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

    /// Modal drawer controlled by `controller`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn modal(
        name: impl Into<String>,
        entries: Vec<DrawerEntry>,
        controller: DrawerController,
    ) -> Self {
        Self::build(name, entries, DrawerVariant::Modal, controller)
    }

    /// Shortcut: destinations only.
    pub fn destinations_only(destinations: Vec<NavDestination>) -> Vec<DrawerEntry> {
        destinations
            .into_iter()
            .map(DrawerEntry::Destination)
            .collect()
    }

    /// Sets the initially selected destination, without a callback.
    pub fn with_selected(mut self, index: usize) -> Self {
        self.core.set_selected(index);
        self.retained.mark(Dirty::PAINT);
        self
    }

    with_disabled_builder!(
                /// Disables (or enables) the whole drawer.
        field core.disabled, mark Dirty::PAINT
    );

    /// Largest count shown in full in the badge (minimum 1).
    pub fn with_max_badge_count(mut self, max: u32) -> Self {
        self.core.max_badge = max.max(1);
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Asked before the modal drawer closes itself (Escape, the system Back or
    /// a click outside); returning `false` keeps it open. Choosing a
    /// destination and the controller are not asked. Same contract as the
    /// dialog's `with_confirm_dismiss`.
    pub fn with_confirm_dismiss(mut self, confirm: impl Fn() -> bool + 'static) -> Self {
        self.confirm = Some(std::rc::Rc::new(confirm));
        self
    }

    /// Close button (X) at the top of the modal drawer (default: no; the drawer
    /// closes on tapping outside or dragging toward the edge it came from).
    pub fn with_close_button(mut self, enabled: bool) -> Self {
        self.close_button = enabled;
        self
    }

    /// Required decision: the user does not close the modal drawer (click outside,
    /// drag, X, Escape and Back); only the controller or the choice of a
    /// destination closes it.
    pub fn with_required_decision(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Closes the modal drawer when a destination is chosen (default: yes).
    pub fn with_close_on_select(mut self, close: bool) -> Self {
        self.close_on_select = close;
        self
    }

    /// Turns the open and close animation on or off.
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.reveal.set_enabled(enabled);
        self.retained.mark(Dirty::TICK);
        self
    }

    /// Sets the callback invoked with the index when the user chooses a destination.
    pub fn with_on_selected(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.core.on_selected = Some(std::rc::Rc::new(callback));
        self
    }

    /// Alias of [`with_on_selected`](Self::with_on_selected) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(usize) + 'static) -> Self {
        self.with_on_selected(callback)
    }

    /// Drawer variant.
    pub fn variant(&self) -> DrawerVariant {
        self.variant
    }

    /// Open controller of the drawer.
    pub fn controller(&self) -> &DrawerController {
        &self.controller
    }

    /// Whether the drawer is open (always, when permanent).
    pub fn is_open(&self) -> bool {
        self.variant == DrawerVariant::Standard || self.controller.is_open()
    }

    /// Destinations of the drawer, in order.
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

    /// Programmatic selection of destination `index`, without a callback.
    pub fn select(&mut self, index: usize) {
        self.core.select(index);
        self.retained.mark(Dirty::PAINT);
    }

    /// Sets or removes the badge of destination `index`.
    pub fn set_badge(&mut self, index: usize, badge: Option<BadgeContent>) {
        if let Some(d) = self.core.destinations.get_mut(index) {
            d.badge = badge;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Indicator progress of destination `index` (0 to 1).
    pub fn indicator_progress(&self, index: usize) -> f32 {
        self.core.reveal(index)
    }

    /// Opening progress of the modal variant.
    pub fn reveal_progress(&self) -> f32 {
        self.reveal.value()
    }

    fn sizes(&self) -> &md3_design::NavigationMetrics {
        &self.metrics.components().navigation
    }

    fn visible(&self) -> bool {
        match self.variant {
            DrawerVariant::Standard => true,
            DrawerVariant::Modal => self.controller.is_open() || self.reveal.value() > 0.0,
        }
    }

    fn item_height(&self) -> f32 {
        self.sizes().item_height.max(
            self.metrics.type_style(TypeRole::LabelLarge).line_height
                + 2.0 * self.metrics.padding(8.0),
        )
    }

    /// The X appears: modal drawer with the button on and no required decision.
    fn shows_close(&self) -> bool {
        self.variant == DrawerVariant::Modal && self.close_button && !self.required
    }

    /// Space the X takes at the top of the panel.
    fn close_row(&self) -> f32 {
        if self.shows_close() {
            self.metrics.components().touch_target
        } else {
            0.0
        }
    }

    /// Target of the X at the top, on the end edge of panel `panel`.
    fn close_rect(&self, panel: LayoutRect) -> LayoutRect {
        let touch = self.metrics.components().touch_target;
        let x = if self.rtl {
            panel.x + 4.0
        } else {
            panel.x + panel.width - touch - 4.0
        };
        LayoutRect::new(x, panel.y + 4.0, touch, touch)
    }

    /// Fraction of the panel in view: opening, drag in progress and exit after a drag.
    fn shown(&self) -> f32 {
        let w = self.panel_width(self.viewport.get().width).max(1.0);
        let dragged = 1.0 - (self.drag_offset / w).clamp(0.0, 1.0);
        (self.reveal.value().clamp(0.0, 1.0) * self.close_scale).min(dragged)
    }

    fn inset(&self) -> f32 {
        (self.sizes().drawer_width - self.sizes().drawer_indicator_width) * 0.5
    }

    /// Width of the panel for window `viewport` (modal) or of the layout.
    pub fn panel_width(&self, viewport_width: f32) -> f32 {
        let w = self.sizes().drawer_width;
        match self.variant {
            DrawerVariant::Standard => w,
            DrawerVariant::Modal => {
                w.min((viewport_width - self.metrics.components().touch_target).max(0.0))
            }
        }
    }

    /// Panel of the modal variant, fully open, in window `viewport`.
    pub fn modal_panel_rect(&self, viewport: LayoutRect) -> LayoutRect {
        let w = self.panel_width(viewport.width);
        // In RTL the panel anchors to the right edge of the window.
        let x = if self.rtl {
            viewport.x + viewport.width - w
        } else {
            viewport.x
        };
        LayoutRect::new(x, viewport.y, w, viewport.height)
    }

    fn content_height(&self) -> f32 {
        let inset = self.inset();
        let rows: f32 = self
            .entries
            .iter()
            .map(|e| match e {
                DrawerEntry::Destination(_) | DrawerEntry::Header(_) => self.item_height(),
                DrawerEntry::Divider => self.sizes().item_padding,
            })
            .sum();
        rows + 2.0 * inset + self.close_row()
    }

    /// Geometry of the destinations and rectangles of the other rows in panel `p`.
    fn layout_entries(&self, p: LayoutRect) -> (Vec<ItemGeometry>, Vec<(usize, LayoutRect)>) {
        let s = *self.sizes();
        let inset = self.inset();
        let h = self.item_height();
        let mut y = p.y + inset + self.close_row();
        let mut geos = Vec::new();
        let mut others = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            match e {
                DrawerEntry::Destination(_) => {
                    let item = LayoutRect::new(p.x, y, p.width, h);
                    let indicator =
                        LayoutRect::new(p.x + inset, y, (p.width - 2.0 * inset).max(0.0), h);
                    let icon_x = if self.rtl {
                        indicator.x + indicator.width - s.item_padding - s.icon_size
                    } else {
                        indicator.x + s.item_padding
                    };
                    let icon = LayoutRect::new(
                        icon_x,
                        y + (h - s.icon_size) * 0.5,
                        s.icon_size,
                        s.icon_size,
                    );
                    let label_x = match (self.rtl, self.core.destinations.get(geos.len())) {
                        // Label to the left of the icon, not going past the indicator.
                        (true, Some(d)) => {
                            let w = styled_text_width(
                                &d.label,
                                &self.metrics.type_style(TypeRole::LabelLarge),
                            );
                            (icon.x - s.drawer_icon_label_space - w)
                                .max(indicator.x + s.item_padding)
                        }
                        _ => icon.x + s.icon_size + s.drawer_icon_label_space,
                    };
                    geos.push(ItemGeometry {
                        item,
                        indicator,
                        icon,
                        label: Some((label_x, indicator)),
                    });
                    y += h;
                }
                DrawerEntry::Header(_) => {
                    others.push((i, LayoutRect::new(p.x, y, p.width, h)));
                    y += h;
                }
                DrawerEntry::Divider => {
                    others.push((i, LayoutRect::new(p.x, y, p.width, s.item_padding)));
                    y += s.item_padding;
                }
            }
        }
        (geos, others)
    }

    /// Hit areas of the destinations in panel `panel`.
    pub fn item_rects(&self, panel: LayoutRect) -> Vec<LayoutRect> {
        self.layout_entries(panel)
            .0
            .into_iter()
            .map(|g| g.item)
            .collect()
    }

    fn slid_panel(&self, viewport: LayoutRect) -> LayoutRect {
        let p = self.modal_panel_rect(viewport);
        let hidden = 1.0 - self.shown();
        let dx = if self.rtl { p.width } else { -p.width };
        LayoutRect::new(p.x + dx * hidden, p.y, p.width, p.height)
    }

    fn draw(
        &self,
        panel: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let (geos, others) = self.layout_entries(panel);
        let (fill, radii) = match self.variant {
            DrawerVariant::Standard => (s.surface, [0.0; 4]),
            DrawerVariant::Modal => {
                let r = self.sizes().drawer_corner_radius;
                let radii = if self.rtl {
                    [r, 0.0, 0.0, r]
                } else {
                    [0.0, r, r, 0.0]
                };
                (s.surface_container_low, radii)
            }
        };
        out.push(shape(panel, clip, radii, fill, none, 0.0));
        let inner = clip.intersect(panel);
        for (i, r) in others {
            if matches!(self.entries.get(i), Some(DrawerEntry::Divider)) {
                let line = LayoutRect::new(
                    r.x + (self.inset() + self.sizes().item_padding),
                    r.y + r.height * 0.5,
                    (r.width - (self.inset() + self.sizes().item_padding) * 2.0).max(0.0),
                    1.0,
                );
                out.push(shape(line, inner, [0.0; 4], s.outline_variant, none, 0.0));
            }
        }
        self.core.paint(&geos, inner, theme, out);
    }

    fn draw_text(
        &self,
        panel: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let (geos, others) = self.layout_entries(panel);
        let inner = clip.intersect(panel);
        let header = self.metrics.type_style(TypeRole::TitleSmall);
        let item = self.metrics.type_style(TypeRole::LabelLarge);
        for (i, r) in others {
            if let Some(DrawerEntry::Header(title)) = self.entries.get(i) {
                let x = r.x + (self.inset() + self.sizes().item_padding);
                let text = iron_engine_core::text::layout::ellipsize_weighted(
                    title,
                    header.size,
                    header.weight,
                    (r.width - x + r.x).max(1.0),
                );
                // In RTL the title aligns to the right edge.
                let x = if self.rtl {
                    let pad = self.inset() + self.sizes().item_padding;
                    (r.x + r.width - pad - styled_text_width(&text, &header)).max(x)
                } else {
                    x
                };
                out.push(styled_label_command(
                    &text,
                    x,
                    r,
                    &header,
                    s.on_surface_variant,
                    inner,
                ));
            }
        }
        self.core.paint_text(
            &geos,
            inner,
            theme,
            s.on_secondary_container,
            self.sizes().icon_size,
            item,
            out,
        );
        if self.shows_close() {
            let close = self.close_rect(panel);
            out.push(TextDrawCommand::icon(
                md3_icons::Md3IconPaths::CLOSE,
                close.x + (close.width - 24.0) * 0.5,
                close.y + (close.height - 24.0) * 0.5,
                24,
                s.on_surface_variant.to_linear_f32_rgba(),
                inner.to_array(),
            ));
        }
    }

    fn draw_badges(
        &self,
        panel: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.core.has_badge() {
            let (geos, _) = self.layout_entries(panel);
            self.core
                .paint_badges(&geos, clip.intersect(panel), theme, self.metrics, out);
        }
    }

    fn draw_badge_text(
        &self,
        panel: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.core.has_badge() {
            let (geos, _) = self.layout_entries(panel);
            self.core
                .paint_badge_text(&geos, clip.intersect(panel), theme, self.metrics, out);
        }
    }

    /// Escape, Back or a click outside: closes unless the app refuses.
    fn dismiss_by_user(&mut self) {
        if self.required {
            return;
        }
        if self.confirm.as_ref().is_none_or(|confirm| confirm()) {
            self.controller.close();
        }
    }

    fn close_if_modal(&mut self) {
        if self.variant == DrawerVariant::Modal {
            self.controller.close();
        }
    }

    /// Dragging the modal panel toward the edge it came from: follows the finger and,
    /// on release past 30 % of the width, closes (if the app and the mode allow).
    /// `Some` when the event belongs to the drag and does not continue to the items.
    fn drag_event(&mut self, event: &DomEvent, panel: LayoutRect) -> Option<EventResponse> {
        let rtl = self.rtl;
        let toward_edge = |start: f32, x: f32| if rtl { x - start } else { start - x };
        match event.kind {
            DomEventKind::PointerDown { .. }
                if panel.contains_point(event.client_x, event.client_y) =>
            {
                self.drag = Some((event.client_x, false));
                self.drag_offset = 0.0;
                None
            }
            DomEventKind::PointerMove { .. } => {
                let (start, moved) = self.drag?;
                let distance = toward_edge(start, event.client_x);
                let moved = moved || distance.abs() > DRAWER_DRAG_SLOP;
                self.drag = Some((start, moved));
                if !moved {
                    return None;
                }
                self.drag_offset = distance.max(0.0);
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                let (_, moved) = self.drag.take()?;
                if !moved {
                    return None;
                }
                self.suppress_click = true;
                let width = panel.width.max(1.0);
                if self.drag_offset > width * DRAWER_CLOSE_FRACTION {
                    let shown = 1.0 - (self.drag_offset / width).clamp(0.0, 1.0);
                    self.dismiss_by_user();
                    if !self.controller.is_open() {
                        self.close_scale = shown;
                    }
                }
                self.drag_offset = 0.0;
                Some(EventResponse::Consumed)
            }
            DomEventKind::Click if std::mem::take(&mut self.suppress_click) => {
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }

    fn panel_for_events(&self, rect: LayoutRect) -> LayoutRect {
        match self.variant {
            DrawerVariant::Standard => rect,
            DrawerVariant::Modal => self.modal_panel_rect(self.viewport.get()),
        }
    }
}

impl Widget for Md3NavigationDrawer {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// Idle with no pending tick and no open-state change coming from the `Signal`.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.controller.is_open() == self.was_open
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn requires_ordered_paint(&self) -> bool {
        self.variant == DrawerVariant::Modal && self.visible()
    }

    /// The badges of a modal drawer close its paint (`render_overlay`). One
    /// flat layer would draw every icon over them, so they are split off into
    /// a group that is drawn in order.
    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::PaintCommand>,
    ) {
        use iron_engine_core::scene::paint::append_paint;
        let _ = rect;
        if !overlay || !self.requires_ordered_paint() || !self.core.has_badge() {
            append_paint(out, primitives, text);
            return;
        }
        let (mut pills, mut labels) = (Vec::new(), Vec::new());
        self.draw_badges(self.slid_panel(clip), clip, theme, &mut pills);
        self.draw_badge_text(self.slid_panel(clip), clip, theme, &mut labels);
        let (under, pills) = primitives.split_at(primitives.len().saturating_sub(pills.len()));
        let (under_text, labels) = text.split_at(text.len().saturating_sub(labels.len()));
        let mut commands = Vec::new();
        append_paint(&mut commands, under, under_text);
        append_paint(&mut commands, pills, labels);
        out.push(iron_engine_core::scene::PaintCommand::Transform {
            matrix: iron_engine_core::scene::Affine2::IDENTITY,
            clip,
            opacity: 1.0,
            commands,
        });
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.reveal.set_motion(&ctx.motion);
        self.metrics = ctx.ui_metrics;
        self.core.strings = ctx.strings();
        if self.core.sync_style(ctx) {
            self.retained.mark(Dirty::PAINT);
        }
        let rtl = ctx.is_rtl();
        if rtl != self.rtl {
            self.rtl = rtl;
            self.core.rtl_labels = rtl;
            self.retained.mark(Dirty::ALL);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let mut style = FlexDivStyle::col();
        match self.variant {
            DrawerVariant::Standard => {
                style = style
                    .with_width(CssValue::Dp(self.sizes().drawer_width))
                    .with_height(CssValue::Percent(100.0));
                style.min_height = CssValue::Dp(self.content_height());
            }
            DrawerVariant::Modal => {
                // Absolute anchor of 1 dp: an empty node would suppress the window
                // overlay, and the parent's flow must not change.
                style = style
                    .with_position(iron_engine_core::css::flexbox::LayoutPosition::Absolute)
                    .with_width(CssValue::Dp(1.0))
                    .with_height(CssValue::Dp(1.0));
                style.inset_left = CssValue::Dp(0.0);
                style.inset_top = CssValue::Dp(0.0);
            }
        }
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
        if self.variant == DrawerVariant::Standard {
            self.draw(rect, clip, theme, out);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.variant == DrawerVariant::Standard {
            self.draw_text(rect, clip, theme, out);
        }
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        self.variant == DrawerVariant::Modal
    }

    fn overlay_is_modal(&self) -> bool {
        self.variant == DrawerVariant::Modal && self.visible()
    }

    fn modal_stamp(&self) -> u64 {
        self.stamp
            .track(self.variant == DrawerVariant::Modal && self.controller.is_open())
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.variant != DrawerVariant::Modal {
            self.draw_badges(rect, clip, theme, out);
            return;
        }
        self.viewport.set(clip);
        if !self.visible() {
            return;
        }
        let scrim = self.metrics.components().sheet.scrim_opacity * self.shown();
        out.push(iron_controls::widget_kit::overlay_core::scrim(clip, scrim));
        self.draw(self.slid_panel(clip), clip, theme, out);
        self.draw_badges(self.slid_panel(clip), clip, theme, out);
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.variant != DrawerVariant::Modal {
            self.draw_badge_text(rect, clip, theme, out);
        } else if self.visible() {
            self.draw_text(self.slid_panel(clip), clip, theme, out);
            self.draw_badge_text(self.slid_panel(clip), clip, theme, out);
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _boxes: &mut LayoutBoxes,
    ) {
        if self.variant != DrawerVariant::Modal {
            return;
        }
        self.viewport.set(clip);
        if self.controller.is_open() {
            hits.push(WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: clip,
                clip,
                z_layer: u32::MAX / 2,
                is_focusable: true,
            });
        }
    }

    fn is_hit_testable(&self) -> bool {
        self.variant == DrawerVariant::Standard
    }

    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        (self.variant == DrawerVariant::Modal && self.controller.is_open()).then(|| {
            KeyboardFocusScope {
                owner: self.id,
                members: vec![self.id],
            }
        })
    }

    fn dismiss_active_modal(&mut self) -> bool {
        if self.variant == DrawerVariant::Modal && self.controller.is_open() {
            self.dismiss_by_user();
            true
        } else {
            false
        }
    }

    fn has_open_popup(&self) -> bool {
        self.variant == DrawerVariant::Modal && self.controller.is_open()
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover and selection change the paint; closing changes the open state.
        self.retained.mark(Dirty::ALL);
        if self.variant == DrawerVariant::Modal && !self.controller.is_open() {
            return EventResponse::Ignored;
        }
        let panel = self.panel_for_events(rect);
        let modal = self.variant == DrawerVariant::Modal;
        if modal {
            if let Some(response) = self.drag_event(event, panel) {
                return response;
            }
            if self.shows_close()
                && matches!(event.kind, DomEventKind::Click)
                && self
                    .close_rect(panel)
                    .contains_point(event.client_x, event.client_y)
            {
                self.dismiss_by_user();
                return EventResponse::Consumed;
            }
            if iron_controls::widget_kit::overlay_core::is_escape(event)
                || iron_controls::widget_kit::overlay_core::light_dismiss(
                    event,
                    iron_controls::widget_kit::overlay_core::DismissOn::Click,
                    &[panel],
                )
            {
                self.dismiss_by_user();
                return EventResponse::Consumed;
            }
            let outside = !panel.contains_point(event.client_x, event.client_y);
            match event.kind {
                DomEventKind::PointerDown { .. } | DomEventKind::PointerUp { .. } if outside => {
                    return EventResponse::Consumed;
                }
                _ => {}
            }
        }
        let rects = self.item_rects(panel);
        let activating = matches!(event.kind, DomEventKind::Click)
            || is_activation_key(event)
            || matches!(
                event.kind,
                DomEventKind::AccessibilityItem { activate: true, .. }
            );
        let response = self
            .core
            .handle(event, &rects, KEY_UP, KEY_DOWN)
            .unwrap_or(EventResponse::Ignored);
        if modal && self.close_on_select && activating && response == EventResponse::Consumed {
            self.close_if_modal();
        }
        if modal && response == EventResponse::Ignored {
            return match key_code(event) {
                Some(_) => EventResponse::Ignored,
                None => EventResponse::Consumed,
            };
        }
        response
    }

    fn is_focusable(&self) -> bool {
        match self.variant {
            DrawerVariant::Standard => self.core.is_focusable(),
            DrawerVariant::Modal => self.controller.is_open() && self.core.is_focusable(),
        }
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // Items are laid out in the panel `draw` paints (slid for the modal).
        let panel = match self.variant {
            DrawerVariant::Standard => rect,
            DrawerVariant::Modal => self.slid_panel(self.viewport.get()),
        };
        let (geos, _) = self.layout_entries(panel);
        match self.core.focus_indicator(&geos) {
            Some((shape, radii)) => {
                iron_engine_core::core::widget::FocusRing::Shape { rect: shape, radii }
            }
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.core.set_reduced_motion(reduced);
        self.reveal.set_reduced_motion(reduced);
        self.reveal
            .set_target(if self.controller.is_open() { 1.0 } else { 0.0 });
        self.retained.mark(Dirty::ALL);
    }

    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake_binding.bind(&self.controller.0, wakeup);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let open = self.controller.is_open();
        self.reveal.set_target(if open { 1.0 } else { 0.0 });
        let moving = self.reveal.tick(dt);
        let changed = open != self.was_open;
        self.was_open = open;
        if open || self.reveal.value() <= 0.0 {
            self.close_scale = 1.0;
        }
        let active = self.core.tick(dt);
        if self.core.fading {
            self.retained.mark(Dirty::PAINT);
        }
        active | moving | changed
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if self.variant == DrawerVariant::Modal && !self.controller.is_open() {
            return None;
        }
        let rect = self.panel_for_events(rect);
        let mut node = self.core.node(self.id, rect);
        node.is_focusable = self.is_focusable();
        if self.variant == DrawerVariant::Modal {
            node.expanded = Some(true);
            node.modal = true;
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        if self.variant == DrawerVariant::Modal && !self.controller.is_open() {
            return Vec::new();
        }
        let panel = self.panel_for_events(rect);
        let (geos, _) = self.layout_entries(panel);
        let mut nodes = self.core.virtual_nodes_in(&geos, panel, self.core.strings);
        if self.shows_close() {
            nodes.push(
                AccessibleNode::new(
                    self.close_id,
                    iron_engine_core::core::accessibility::AccessibilityRole::Button,
                    self.close_rect(panel),
                )
                .with_label(self.core.strings.close),
            );
        }
        nodes
    }
}
