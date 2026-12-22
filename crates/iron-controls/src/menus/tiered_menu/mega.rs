//! Mega menu: category bar and overlay with columns ([`Md3MegaMenu`]).

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

// ------------------------------------------------------------------ MegaMenu
/// Mega menu: category bar and an overlay with columns (see the module).
pub struct Md3MegaMenu {
    pub(super) id: WidgetId,
    pub(super) retained: Retained,
    pub(super) metrics: UiMetrics,
    pub(super) strings: &'static UiStrings,
    /// Text direction.
    pub(super) rtl: bool,
    pub(super) categories: Vec<MegaMenuCategory>,
    pub(super) focus: usize,
    pub(super) focused: bool,
    pub(super) hovered_title: Option<usize>,
    pub(super) open: Option<usize>,
    /// Highlighted item: (column, item).
    pub(super) cursor: Option<(usize, usize)>,
    pub(super) typeahead: TypeAhead,
    pub(super) on_action: Option<Rc<ActionCallback>>,
    pub(super) last_action: Option<String>,
    pub(super) bar_rect: Cell<LayoutRect>,
    pub(super) viewport: Cell<LayoutRect>,
    pub(super) title_ids: Vec<WidgetId>,
    pub(super) ids: MenuIds,
    /// Panel scrolling when it is taller than the viewport.
    pub(super) scroll: f32,
    /// Glass on the navigation layer (open panel), read from the layout
    /// context.
    pub(super) glass: bool,
    /// Floating surfaces of the last overlay paint (they become glass).
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
    /// Explicit changes over the theme's `MegaMenu` slot (the title strip);
    /// its state patches style the titles and the panel rows (`MenuItem`
    /// slot).
    style: crate::widget_kit::style::StyleOverride,
    /// Style by state of the titles of the bar, keyed by title index.
    titles: RowFade<usize>,
    /// Style by state of the panel rows, keyed by (column, row).
    rows: RowFade<MenuRowKey>,
}

impl std::fmt::Debug for Md3MegaMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3MegaMenu")
            .field("categories", &self.categories.len())
            .field("open", &self.open)
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

impl Md3MegaMenu {
    /// The link of the open title `open` to its panel: the panel's `Menu`
    /// node (the one `virtual_accessibility_nodes` publishes) and the lit
    /// item.
    fn panel_link(&self, open: usize) -> MenuLink {
        let active = match (self.open, self.cursor) {
            (Some(o), Some((c, i))) if o == open => Some(self.ids.id(&[o, c, i])),
            _ => None,
        };
        MenuLink::new(self.ids.id(&[open, MENU_NODE]), active)
    }

    crate::style_override_builders!();

    /// Creates the mega menu from the given categories.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(categories: Vec<MegaMenuCategory>) -> Self {
        let title_ids = categories.iter().map(|_| WidgetId::next()).collect();
        Self {
            id: WidgetId::next(),
            retained: Retained::new(),
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            rtl: false,
            glass: false,
            surfaces: Default::default(),
            style: Default::default(),
            titles: RowFade::default(),
            rows: RowFade::default(),
            categories,
            focus: 0,
            focused: false,
            hovered_title: None,
            open: None,
            cursor: None,
            typeahead: TypeAhead::default(),
            on_action: None,
            last_action: None,
            bar_rect: Cell::new(LayoutRect::default()),
            viewport: Cell::new(LayoutRect::default()),
            title_ids,
            ids: MenuIds::default(),
            scroll: 0.0,
        }
    }

    with_id_builder!();

    /// Sets the callback invoked with the id of the activated item (builder).
    pub fn with_on_action(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_action = Some(Rc::new(callback));
        self
    }

    /// Categories of the mega menu.
    pub fn categories(&self) -> &[MegaMenuCategory] {
        &self.categories
    }

    /// Index of the open category, if any.
    pub fn open_category(&self) -> Option<usize> {
        self.open
    }

    /// Index of the title that has keyboard focus.
    pub fn focused_title(&self) -> usize {
        self.focus
    }

    /// Highlighted item: (column, item).
    pub fn cursor(&self) -> Option<(usize, usize)> {
        self.cursor
    }

    /// Label of the active category, if any.
    pub fn active_label(&self) -> Option<String> {
        let (c, i) = self.cursor?;
        self.column_items(c)
            .get(i)
            .map(|item| parse_mnemonic(&item.label).text)
    }

    /// Whether the item with id `id` is checked.
    pub fn is_checked(&self, id: &str) -> bool {
        self.categories
            .iter()
            .flat_map(|c| c.columns.iter())
            .find_map(|col| find_item(&col.items, id))
            .is_some_and(|i| i.checked)
    }

    /// Id of the last activated item, if any.
    pub fn last_action(&self) -> Option<&str> {
        self.last_action.as_deref()
    }

    /// Rectangle of the open panel in the last known geometry.
    pub fn panel_rect(&self) -> Option<LayoutRect> {
        self.geometry(self.bar_rect.get(), self.viewport.get())
            .map(|g| g.panel)
    }

    /// Rectangles of the category titles, computed from `rect`.
    pub fn title_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        let mut x = rect.x + self.metrics.components().menu_bar.bar_inset;
        self.categories
            .iter()
            .map(|c| {
                let w = styled_text_width(&parse_mnemonic(&c.label).text, &style)
                    + self.metrics.components().menu_bar.title_padding * 2.0;
                let r = LayoutRect::new(
                    x,
                    rect.y + self.metrics.components().menu_bar.bar_inset,
                    w,
                    (rect.height - self.metrics.components().menu_bar.bar_inset * 2.0).max(0.0),
                );
                x += w;
                r
            })
            .collect()
    }

    pub(super) fn mm(&self) -> MenuMetrics {
        MenuMetrics::new(self.metrics)
    }

    /// The interaction state title `i` is painted in: the open title is
    /// `selected`; a title with nothing to open is only `disabled`.
    fn title_state(&self, i: usize) -> InteractionState {
        let base = InteractionState::REST.selected(self.open == Some(i));
        if !self.enabled(i) {
            return base.disabled(true);
        }
        // The title the keyboard is on, while the focus shows, is hovered
        // and focused; the one under the pointer is hovered.
        let key = self.key_title() == Some(i);
        base.hovered(key || self.hovered_title == Some(i))
            .focused(key)
    }

    /// The title with keyboard focus, while the focus shows.
    fn key_title(&self) -> Option<usize> {
        (self.focused && iron_engine_core::core::interaction::focus_visible()).then_some(self.focus)
    }

    /// The hot title for the style by state: the one under the pointer, else
    /// the one with keyboard focus.
    fn hot_title(&self) -> Option<(usize, InteractionState)> {
        let i = self
            .hovered_title
            .filter(|&i| self.enabled(i))
            .or(self.key_title())?;
        Some((i, self.title_state(i)))
    }

    /// What the state of title `i` changes, on a title `height` dp tall.
    fn title_mix(&self, theme: &ThemeManager, i: usize, height: f32) -> StateMix {
        self.titles
            .mix(theme, StyleSlot::MenuItem, &self.style, height, i, || {
                self.title_state(i)
            })
    }

    /// The state of the highlighted panel row: hovered, and focused when the
    /// keyboard put the highlight there (the focus shows).
    fn cursor_state() -> ItemState {
        ItemState {
            hovered: true,
            focus_visible: iron_engine_core::core::interaction::focus_visible(),
            pressed: false,
        }
    }

    /// The hot panel row for the style by state: the highlighted item.
    fn hot_row(&self) -> Option<(MenuRowKey, InteractionState)> {
        let (c, i) = self.cursor?;
        let item = self.column_items(c).get(i)?;
        Some(((c, i), row_state(item, Self::cursor_state())))
    }

    fn touched(&self) {
        self.retained.mark(Dirty::PAINT.union(Dirty::TEXT));
    }

    pub(super) fn column_items(&self, column: usize) -> &[Md3MenuItem] {
        self.open
            .and_then(|o| self.categories.get(o))
            .and_then(|c| c.columns.get(column))
            .map_or(&[], |c| c.items.as_slice())
    }

    pub(super) fn columns(&self) -> usize {
        self.open
            .and_then(|o| self.categories.get(o))
            .map_or(0, |c| c.columns.len())
    }

    pub(super) fn enabled(&self, i: usize) -> bool {
        self.categories
            .get(i)
            .is_some_and(MegaMenuCategory::is_enabled)
    }
}

impl Widget for Md3MegaMenu {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        (0..self.categories.len()).any(|i| self.enabled(i))
    }

    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // `render` paints the 2 dp focus ring on the focused title.
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        self.rtl = ctx.is_rtl();
        self.glass = ctx.is_glass(md3_design::StyleSlot::Menu);
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        if self.titles.sync(StyleSlot::MenuItem, &self.style, ctx)
            | self.rows.sync(StyleSlot::MenuItem, &self.style, ctx)
        {
            self.touched();
        }
        let height = self.metrics.row_height(40.0, 20.0, 10.0)
            + self.metrics.components().menu_bar.bar_inset * 2.0;
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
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
        self.bar_rect.set(rect);
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let inner = clip.intersect(rect);
        let strip = crate::widget_kit::style::resolve(
            theme,
            md3_design::StyleSlot::MegaMenu,
            &self.style,
            rect.height,
        );
        out.push(crate::widget_kit::style::paint_surface(
            theme, &strip, rect, inner, 1.0,
        ));
        let levels = theme.state_layers();
        for (i, r) in self.title_rects(rect).into_iter().enumerate() {
            let radius = [r.height * 0.5; 4];
            // The theme's opacities: an open title (its menu is showing)
            // over a hovered one over the keyboard-focused one.
            let opacity = if self.open == Some(i) {
                crate::widget_kit::state_layer::activated_opacity(&levels)
            } else if self.hovered_title == Some(i) && self.enabled(i) {
                levels.hover
            } else if self.focused && self.focus == i {
                levels.focus
            } else {
                0.0
            };
            let mix = self.title_mix(theme, i, r.height);
            out.extend(mix.part(r, inner, radius, None, 1.0));
            let opacity = mix.layer_opacity(opacity);
            if opacity > 0.0 {
                let mut p = shape(r, inner, radius, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(s.on_surface), opacity);
                out.push(p);
            }
            if self.focused && self.focus == i && self.open.is_none() {
                out.push(crate::widget_kit::expressive_support::focus_ring_shape(
                    r, inner, radius, theme,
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
        // The titles read on the strip that was actually painted.
        let on_strip = crate::widget_kit::style::resolve(
            theme,
            md3_design::StyleSlot::MegaMenu,
            &self.style,
            rect.height,
        )
        .on_fill;
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        let inner = clip.intersect(rect);
        for (i, r) in self.title_rects(rect).into_iter().enumerate() {
            let Some(cat) = self.categories.get(i) else {
                continue;
            };
            let color = self
                .title_mix(theme, i, r.height)
                .content(if self.enabled(i) {
                    on_strip
                } else {
                    on_strip.with_alpha(97)
                });
            out.push(styled_label_command(
                &parse_mnemonic(&cat.label).text,
                r.x + self.metrics.components().menu_bar.title_padding,
                r,
                &style,
                color,
                inner.intersect(r),
            ));
        }
    }

    fn requires_ordered_paint(&self) -> bool {
        self.open.is_some()
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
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

    fn has_open_popup(&self) -> bool {
        self.open.is_some()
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
        self.bar_rect.set(rect);
        self.viewport.set(clip);
        self.surfaces.begin(out.len());
        let Some(g) = self.geometry(rect, clip) else {
            return;
        };
        let mm = self.mm();
        let local = self.style.states_only();
        paint_surface(
            g.panel,
            clip,
            theme,
            true,
            &crate::widget_kit::style::StyleOverride::NONE,
            &self.surfaces,
            out,
        );
        for (c, (_, list)) in g.columns.iter().enumerate() {
            let hovered = self.cursor.filter(|(cc, _)| *cc == c).map(|(_, i)| i);
            paint_level(
                self.column_items(c),
                LevelPaint {
                    rect: *list,
                    hovered,
                    open_child: None,
                    show_mnemonics: false,
                    elevated: false,
                    scroll: 0.0,
                    focus_visible: false,
                    rtl: self.rtl,
                    // The panel is the surface; a column over it would cover
                    // a translucent or glass panel.
                    style: Default::default(),
                    container: false,
                    rows: RowStyle {
                        fade: &self.rows,
                        local: &local,
                        depth: c,
                    },
                },
                &mm,
                theme,
                clip.intersect(g.panel),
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
        let Some(g) = self.geometry(rect, clip) else {
            return;
        };
        let s = theme.scheme();
        let mm = self.mm();
        let local = self.style.states_only();
        let heading = self.metrics.type_style(TypeRole::TitleSmall);
        let columns = self
            .open
            .and_then(|o| self.categories.get(o))
            .map_or(&[][..], |c| c.columns.as_slice());
        for (c, (head, list)) in g.columns.iter().enumerate() {
            if let Some(column) = columns.get(c) {
                out.push(styled_label_command(
                    &column.title,
                    head.x + self.metrics.components().menu_bar.title_padding,
                    *head,
                    &heading,
                    s.primary,
                    clip.intersect(*head),
                ));
            }
            paint_level_text(
                self.column_items(c),
                LevelPaint {
                    rect: *list,
                    hovered: self.cursor.filter(|(cc, _)| *cc == c).map(|(_, i)| i),
                    open_child: None,
                    show_mnemonics: false,
                    elevated: false,
                    scroll: 0.0,
                    focus_visible: false,
                    rtl: self.rtl,
                    style: Default::default(),
                    container: false,
                    rows: RowStyle {
                        fade: &self.rows,
                        local: &local,
                        depth: c,
                    },
                },
                &mm,
                theme,
                clip.intersect(g.panel),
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
        self.bar_rect.set(rect);
        self.viewport.set(clip);
        if let Some(g) = self.geometry(rect, clip) {
            push_popup_hit_boxes(self.id, clip, [rect, g.panel], hits);
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let bar = if self.open.is_some() && self.bar_rect.get().width > 0.0 {
            self.bar_rect.get()
        } else {
            rect
        };
        // A panel taller than the window scrolls (wheel, keyboard reveal).
        if let DomEventKind::Wheel { delta_y, .. } = event.kind {
            if let Some(changed) = self.wheel(bar, event.client_x, event.client_y, delta_y) {
                if changed {
                    self.touched();
                }
                return EventResponse::Consumed;
            }
        }
        let response = self.route(event, rect);
        if matches!(event.kind, DomEventKind::KeyDown { .. }) && self.reveal_cursor(bar) {
            self.touched();
        }
        if response != EventResponse::Ignored {
            self.touched();
        }
        response
    }

    fn tick(&mut self, dt: f32) -> bool {
        if !self.titles.is_styled() {
            return false;
        }
        let (hot_title, hot_row) = (self.hot_title(), self.hot_row());
        let fading = self.titles.tick(|| hot_title, dt) | self.rows.tick(|| hot_row, dt);
        if fading {
            self.touched();
        }
        fading
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.titles.set_reduced_motion(reduced);
        self.rows.set_reduced_motion(reduced);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::MenuBar, rect)
            .with_label(self.strings.mega_menu)
            .with_focusable(self.is_focusable())
            .with_focused(self.focused);
        node.active_descendant = match (self.open, self.cursor) {
            (Some(o), Some((c, i))) => Some(self.ids.id(&[o, c, i])),
            (Some(o), None) => self.title_ids.get(o).copied(),
            _ => self.title_ids.get(self.focus).copied(),
        };
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let size = self.categories.len();
        let mut out: Vec<AccessibleNode> = self
            .title_rects(rect)
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let id = self.title_ids.get(i).copied()?;
                let cat = self.categories.get(i)?;
                // The open title controls its panel (`aria-controls`).
                let link = (self.open == Some(i)).then(|| self.panel_link(i));
                Some(link_trigger(
                    AccessibleNode::new(id, AccessibilityRole::MenuItem, r)
                        .with_label(parse_mnemonic(&cat.label).text)
                        .with_disabled(!self.enabled(i))
                        .with_focusable(self.enabled(i))
                        .with_position(i + 1, size),
                    link,
                ))
            })
            .collect();
        let (Some(open), Some(g)) = (self.open, self.geometry(rect, self.viewport.get())) else {
            return out;
        };
        let mm = self.mm();
        let Some(category) = self.categories.get(open) else {
            return out;
        };
        // The panel is a `Menu` beside its title (APG menu bar), a `Group`
        // per column inside it and the column's items inside their group.
        let menu_id = self.panel_link(open).menu;
        out.push(
            AccessibleNode::new(menu_id, AccessibilityRole::Menu, g.panel)
                .with_label(parse_mnemonic(&category.label).text),
        );
        for (c, (column, (head, list))) in category.columns.iter().zip(&g.columns).enumerate() {
            let group_id = self.ids.id(&[open, c, usize::MAX]);
            // The group covers its title and its items.
            let top = head.y.min(list.y);
            let left = head.x.min(list.x);
            let bottom = (head.y + head.height).max(list.y + list.height);
            let right = (head.x + head.width).max(list.x + list.width);
            out.push(
                AccessibleNode::new(
                    group_id,
                    AccessibilityRole::Group,
                    LayoutRect::new(left, top, right - left, bottom - top),
                )
                .with_label(column.title.clone())
                .with_virtual_parent(menu_id),
            );
            let n = column.items.iter().filter(|i| !i.is_separator()).count();
            let mut pos = 0;
            for (i, (item, r)) in column
                .items
                .iter()
                .zip(item_rects(&column.items, *list, &mm))
                .enumerate()
            {
                if item.is_separator() {
                    out.push(
                        separator_node(self.ids.id(&[open, c, i]), r).with_virtual_parent(group_id),
                    );
                    continue;
                }
                pos += 1;
                out.push(
                    item_node(item, self.ids.id(&[open, c, i]), r, pos, n, None)
                        .with_virtual_parent(group_id),
                );
            }
        }
        out
    }
}
