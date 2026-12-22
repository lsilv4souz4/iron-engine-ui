//! Tiered menu: vertical list with side submenus ([`Md3TieredMenu`]).

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

// ---------------------------------------------------------------- TieredMenu

/// Tiered menu: vertical list with side submenus (see the module).
///
/// ```ignore
/// let menu = Md3TieredMenu::new(vec![
///     Md3MenuItem::new("new", "&New"),
///     Md3MenuItem::new("share", "&Compartilhar").with_submenu(vec![
///         Md3MenuItem::new("mail", "E-mail"),
///     ]),
/// ])
/// .with_on_action(|id| println!("{id}"));
/// ```
pub struct Md3TieredMenu {
    id: WidgetId,
    retained: Retained,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    items: Vec<Md3MenuItem>,
    /// Label of the button in popup mode; `None` is the static list.
    trigger: Option<String>,
    cascade: MenuCascade,
    /// Text direction.
    rtl: bool,
    focused: bool,
    trigger_hovered: bool,
    on_action: Option<Rc<ActionCallback>>,
    last_action: Option<String>,
    own_rect: Cell<LayoutRect>,
    viewport: Cell<LayoutRect>,
    ids: MenuIds,
    /// Glass on the navigation layer (open popup levels), read from the
    /// layout context.
    glass: bool,
    /// Floating surfaces of the last overlay paint (they become glass).
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
    /// Explicit changes over the theme's `Menu` slot (every level); its
    /// state patches style the rows (`MenuItem` slot).
    style: crate::widget_kit::style::StyleOverride,
    /// Style by state of the rows of every level.
    rows: RowFade<MenuRowKey>,
}

impl std::fmt::Debug for Md3TieredMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TieredMenu")
            .field("items", &self.items.len())
            .field("trigger", &self.trigger)
            .field("levels", &self.cascade.levels)
            .finish_non_exhaustive()
    }
}

impl Md3TieredMenu {
    /// Static list (stays on the page; the submenus come out in the overlay).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(items: Vec<Md3MenuItem>) -> Self {
        let mut cascade = MenuCascade::default();
        cascade.open(&items, Highlight::None);
        Self {
            id: WidgetId::next(),
            retained: Retained::new(),
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            items,
            trigger: None,
            cascade,
            rtl: false,
            focused: false,
            trigger_hovered: false,
            on_action: None,
            last_action: None,
            own_rect: Cell::new(LayoutRect::default()),
            viewport: Cell::new(LayoutRect::default()),
            ids: MenuIds::default(),
            glass: false,
            surfaces: Default::default(),
            style: Default::default(),
            rows: RowFade::default(),
        }
    }

    with_id_builder!();
    crate::style_override_builders!();

    /// Button `label` that opens the list in an anchored popup.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn popup(label: impl Into<String>, items: Vec<Md3MenuItem>) -> Self {
        let mut menu = Self::new(items);
        menu.trigger = Some(label.into());
        menu.cascade.close();
        menu
    }

    /// Sets the callback invoked with the id of the activated item (builder).
    pub fn with_on_action(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_action = Some(Rc::new(callback));
        self
    }

    /// Top-level items of the menu.
    pub fn items(&self) -> &[Md3MenuItem] {
        &self.items
    }

    /// Whether the menu works as a popup (without the fixed navigation bar).
    pub fn is_popup(&self) -> bool {
        self.trigger.is_some()
    }

    /// In popup: the list is open. Static: always `true`.
    pub fn is_open(&self) -> bool {
        self.cascade.is_open()
    }

    /// Open levels (the list counts as 1).
    pub fn open_depth(&self) -> usize {
        self.cascade.levels.len()
    }

    /// Label (without `&`) of the highlighted item at the deepest level.
    pub fn active_label(&self) -> Option<String> {
        let (depth, index) = self.cascade.active()?;
        items_at(&self.items, &self.cascade.path(depth))
            .get(index)
            .map(|i| parse_mnemonic(&i.label).text)
    }

    /// Whether the item with id `id` is checked.
    pub fn is_checked(&self, id: &str) -> bool {
        find_item(&self.items, id).is_some_and(|i| i.checked)
    }

    /// Id of the last activated item, if any.
    pub fn last_action(&self) -> Option<&str> {
        self.last_action.as_deref()
    }

    /// Rectangles of the open levels in the last known geometry.
    pub fn menu_rects(&self) -> Vec<LayoutRect> {
        self.levels(self.own_rect.get(), self.viewport.get())
    }

    pub(super) fn mm(&self) -> MenuMetrics {
        MenuMetrics::new(self.metrics)
    }

    fn touched(&self) {
        self.retained.mark(Dirty::PAINT.union(Dirty::TEXT));
    }

    fn levels(&self, own: LayoutRect, viewport: LayoutRect) -> Vec<LayoutRect> {
        if !self.cascade.is_open() {
            return Vec::new();
        }
        let mm = self.mm();
        let first = if self.trigger.is_some() {
            Anchored::MENU
                .resolve(own, level_size(&self.items, &mm), viewport, self.rtl)
                .rect
        } else {
            own
        };
        self.cascade.place(&self.items, first, viewport, &mm)
    }

    /// Levels in the overlay: all of them in popup, the submenus in the static list.
    fn overlay_levels(&self) -> usize {
        if self.trigger.is_some() {
            0
        } else {
            1
        }
    }

    fn has_overlay(&self) -> bool {
        self.cascade.levels.len() > self.overlay_levels()
    }

    pub(super) fn close(&mut self) {
        if self.trigger.is_some() {
            self.cascade.close();
        } else {
            self.cascade.levels.truncate(1);
        }
    }

    fn fire(&mut self, id: String) {
        self.last_action = Some(id.clone());
        if let Some(cb) = &self.on_action {
            cb(&id);
        }
    }

    fn apply(&mut self, outcome: MenuOutcome) -> EventResponse {
        let popup = self.trigger.is_some();
        match outcome {
            MenuOutcome::Ignored => EventResponse::Ignored,
            MenuOutcome::Changed => EventResponse::Consumed,
            MenuOutcome::Activated(id) => {
                self.close();
                self.fire(id);
                EventResponse::Consumed
            }
            MenuOutcome::Close if popup => {
                self.close();
                EventResponse::Consumed
            }
            MenuOutcome::Tab => {
                self.close();
                EventResponse::Ignored
            }
            // Static list: Escape, Left and Right at the first level are the
            // page's (no top-level menus to move to).
            MenuOutcome::Close | MenuOutcome::Next | MenuOutcome::Prev => {
                if popup {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
        }
    }

    fn key(&mut self, event: &DomEvent) -> EventResponse {
        let DomEventKind::KeyDown { key_code, .. } = event.kind else {
            return EventResponse::Ignored;
        };
        if crate::widget_kit::expressive_support::is_activation_repeat(event) {
            // A held Enter or Space opens the menu (or picks) once.
            return EventResponse::Consumed;
        }
        if !self.cascade.is_open() {
            // Popup closed: the trigger opens it.
            return match KeyCode::from_vk(key_code) {
                Some(KeyCode::ArrowDown | KeyCode::Enter | KeyCode::Space) => {
                    self.cascade.open(&self.items, Highlight::First);
                    EventResponse::Consumed
                }
                Some(KeyCode::ArrowUp) => {
                    self.cascade.open(&self.items, Highlight::Last);
                    EventResponse::Consumed
                }
                _ => EventResponse::Ignored,
            };
        }
        let outcome = self.cascade.key(&mut self.items, event);
        self.apply(outcome)
    }

    fn pointer(&mut self, event: &DomEvent, own: LayoutRect) -> EventResponse {
        let (x, y) = (event.client_x, event.client_y);
        let levels = self.levels(own, self.viewport.get());
        let mm = self.mm();
        let on_trigger = self.trigger.is_some() && own.contains_point(x, y);
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                let mut changed =
                    std::mem::replace(&mut self.trigger_hovered, on_trigger) != on_trigger;
                if self.cascade.is_open() {
                    changed |= self.cascade.pointer_move(&self.items, &levels, &mm, x, y);
                }
                if changed {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                let was = std::mem::take(&mut self.trigger_hovered);
                if self.trigger.is_none()
                    && !self.focused
                    && self.cascade.levels.len() == 1
                    && self
                        .cascade
                        .levels
                        .first_mut()
                        .is_some_and(|l| l.hovered.take().is_some())
                {
                    return EventResponse::Handled;
                }
                if was {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } => {
                let inside = on_trigger || levels.iter().any(|r| r.contains_point(x, y));
                if !inside && self.has_overlay() {
                    self.close();
                }
                if inside {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Click => {
                if on_trigger {
                    if self.cascade.is_open() {
                        self.cascade.close();
                    } else {
                        self.cascade.open(&self.items, Highlight::None);
                    }
                    return EventResponse::Consumed;
                }
                if !self.cascade.is_open() {
                    return EventResponse::Ignored;
                }
                let outcome = self.cascade.click(&mut self.items, &levels, &mm, x, y);
                if outcome == MenuOutcome::Ignored {
                    if self.has_overlay() {
                        self.close();
                        return EventResponse::Consumed;
                    }
                    return EventResponse::Ignored;
                }
                self.apply(outcome)
            }
            _ => EventResponse::Ignored,
        }
    }

    fn route(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let own = if self.has_overlay() && self.own_rect.get().width > 0.0 {
            self.own_rect.get()
        } else {
            self.own_rect.set(rect);
            rect
        };
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                if self.trigger.is_none()
                    && self
                        .cascade
                        .levels
                        .first()
                        .is_some_and(|l| l.hovered.is_none())
                {
                    if let Some(level) = self.cascade.levels.first_mut() {
                        level.hovered = self.items.iter().position(focusable);
                    }
                }
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.close();
                EventResponse::Handled
            }
            DomEventKind::PointerCancel => {
                self.close();
                EventResponse::Handled
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let Some(path) = self.ids.key_of(target) else {
                    return EventResponse::Ignored;
                };
                let outcome = activate_path(&mut self.cascade, &mut self.items, &path, activate);
                self.apply(outcome)
            }
            DomEventKind::KeyDown { .. } => self.key(event),
            _ => self.pointer(event, own),
        }
    }
}

impl Widget for Md3TieredMenu {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.items.iter().any(focusable)
    }

    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // `render` paints the 2 dp focus ring on the focused item or level.
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        self.rtl = ctx.is_rtl();
        self.glass = ctx.is_glass(md3_design::StyleSlot::Menu);
        self.cascade.rtl = self.rtl;
        if let Some(reduced) = engine.reduced_motion {
            self.rows.set_reduced_motion(reduced);
        }
        if self.rows.sync(StyleSlot::MenuItem, &self.style, ctx) {
            self.touched();
        }
        let mm = self.mm();
        let (w, h) = match &self.trigger {
            Some(label) => (
                styled_text_width(label, &mm.label)
                    + self.metrics.components().menu_bar.trigger_padding * 2.0
                    + 16.0,
                self.metrics.row_height(40.0, 20.0, 10.0),
            ),
            None => level_size(&self.items, &mm),
        };
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(w))
            .with_height(CssValue::Dp(h));
        style.min_width = CssValue::Dp(w);
        style.min_height = CssValue::Dp(h);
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
        self.own_rect.set(rect);
        let s = theme.scheme();
        let inner = clip.intersect(rect);
        match &self.trigger {
            Some(_) => {
                let radius = [rect.height * 0.5; 4];
                out.push(shape(
                    rect,
                    inner,
                    radius,
                    s.secondary_container,
                    Argb::TRANSPARENT,
                    0.0,
                ));
                // The theme's opacities: an open trigger (its menu is
                // showing) over a hovered one.
                let levels = theme.state_layers();
                let opacity = if self.cascade.is_open() {
                    crate::widget_kit::state_layer::activated_opacity(&levels)
                } else if self.trigger_hovered {
                    levels.hover
                } else {
                    0.0
                };
                if opacity > 0.0 {
                    let mut p = shape(
                        rect,
                        inner,
                        radius,
                        Argb::TRANSPARENT,
                        Argb::TRANSPARENT,
                        0.0,
                    );
                    p.state_color = state_layer(s.on_secondary_container, opacity);
                    out.push(p);
                }
                if self.focused {
                    out.push(crate::widget_kit::expressive_support::focus_ring_shape(
                        rect, inner, radius, theme,
                    ));
                }
            }
            None => {
                let rects = self.levels(rect, self.viewport.get());
                if let Some(first) = rects.first() {
                    paint_cascade(
                        &self.items,
                        &self.cascade,
                        std::slice::from_ref(first),
                        0,
                        false,
                        |depth| self.trigger.is_some() || depth > 0,
                        &self.style,
                        &self.rows,
                        &self.mm(),
                        theme,
                        clip,
                        &Default::default(),
                        out,
                    );
                    if self.focused {
                        // The ring follows the corners the list is painted with.
                        out.push(crate::widget_kit::expressive_support::focus_ring_shape(
                            *first,
                            inner,
                            crate::widget_kit::style::resolve(
                                theme,
                                md3_design::StyleSlot::Menu,
                                &self.style,
                                first.height,
                            )
                            .radii
                            .to_array(),
                            theme,
                        ));
                    }
                }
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
        match &self.trigger {
            Some(label) => {
                let mm = self.mm();
                let text = format!("{label}  ▾");
                let w = styled_text_width(&text, &mm.label);
                out.push(styled_label_command(
                    &text,
                    rect.x + (rect.width - w) * 0.5,
                    rect,
                    &mm.label,
                    s.on_secondary_container,
                    clip.intersect(rect),
                ));
            }
            None => {
                let rects = self.levels(rect, self.viewport.get());
                let shown = rects.get(..rects.len().min(1)).unwrap_or_default();
                paint_cascade_text(
                    &self.items,
                    &self.cascade,
                    shown,
                    0,
                    &self.style,
                    &self.rows,
                    &self.mm(),
                    theme,
                    clip,
                    out,
                );
            }
        }
    }

    fn requires_ordered_paint(&self) -> bool {
        self.has_overlay()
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
        // The marks are of the overlay pass: the main pass has no floating
        // surface of its own.
        if overlay {
            crate::widget_kit::glass_chrome::paint_menu_glass(
                self.glass,
                &self.surfaces,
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

    fn has_open_popup(&self) -> bool {
        self.has_overlay()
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
        self.own_rect.set(rect);
        self.viewport.set(clip);
        self.surfaces.begin(out.len());
        if self.has_overlay() {
            let rects = self.levels(rect, clip);
            paint_cascade(
                &self.items,
                &self.cascade,
                &rects,
                self.overlay_levels(),
                false,
                |depth| self.trigger.is_some() || depth > 0,
                &self.style,
                &self.rows,
                &self.mm(),
                theme,
                clip,
                &self.surfaces,
                out,
            );
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.has_overlay() {
            let rects = self.levels(rect, clip);
            paint_cascade_text(
                &self.items,
                &self.cascade,
                &rects,
                self.overlay_levels(),
                &self.style,
                &self.rows,
                &self.mm(),
                theme,
                clip,
                out,
            );
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        self.own_rect.set(rect);
        self.viewport.set(clip);
        if !self.has_overlay() {
            return;
        }
        let mut rects = vec![rect];
        rects.extend(self.levels(rect, clip));
        push_popup_hit_boxes(self.id, clip, rects, hits);
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Levels taller than the window scroll (wheel, keyboard reveal).
        if let DomEventKind::Wheel { delta_y, .. } = event.kind {
            if self.cascade.is_open() {
                let own = if self.own_rect.get().width > 0.0 {
                    self.own_rect.get()
                } else {
                    rect
                };
                let levels = self.levels(own, self.viewport.get());
                let mm = self.mm();
                if self.cascade.wheel(
                    &self.items,
                    &levels,
                    &mm,
                    event.client_x,
                    event.client_y,
                    delta_y,
                ) {
                    self.touched();
                    return EventResponse::Consumed;
                }
            }
        }
        let response = self.route(event, rect);
        if matches!(event.kind, DomEventKind::KeyDown { .. }) && self.cascade.is_open() {
            let levels = self.levels(self.own_rect.get(), self.viewport.get());
            let mm = self.mm();
            if self.cascade.reveal(&self.items, &levels, &mm) {
                self.touched();
            }
        }
        if response != EventResponse::Ignored || self.cascade.has_pending() {
            self.touched();
        }
        response
    }

    fn tick(&mut self, dt: f32) -> bool {
        let active = self.cascade.tick(&self.items, dt);
        let hot = self
            .rows
            .is_styled()
            .then(|| cascade_hot(&self.items, &self.cascade))
            .flatten();
        let fading = self.rows.tick(|| hot, dt);
        if active || fading {
            self.touched();
        }
        active || fading
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.rows.set_reduced_motion(reduced);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = match &self.trigger {
            // The button controls its open menu (`aria-controls`).
            Some(label) => link_trigger(
                AccessibleNode::new(self.id, AccessibilityRole::Button, rect)
                    .with_label(label.clone()),
                cascade_link(&self.cascade, &self.ids, &[]),
            ),
            None => AccessibleNode::new(self.id, AccessibilityRole::Menu, rect)
                .with_label(self.strings.menu),
        }
        .with_focusable(self.is_focusable())
        .with_focused(self.focused);
        node.active_descendant = active_id(&self.cascade, &self.ids, &[]);
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let rects = self.levels(rect, self.viewport.get());
        let mut out = Vec::new();
        let label = self.trigger.clone().unwrap_or_default();
        // Without a trigger, the static list is this widget's own `Menu` node.
        let root = if self.trigger.is_some() {
            LevelRoot::Menu
        } else {
            LevelRoot::Widget
        };
        level_nodes(
            &self.cascade,
            &self.items,
            &rects,
            &self.mm(),
            &self.ids,
            &[],
            &label,
            root,
            &mut out,
        );
        out
    }
}
