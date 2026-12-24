//! Card view of the grid (`DataGridView::Cards`).
//!
//! One card per row of the page, in a responsive grid: columns =
//! `floor(width / (min_width + gap))` (the theme's `grid_card` group). The title is the column chosen by
//! [`Md3DataGrid::with_card_title_column`] (or the first visible one) and the
//! other visible columns become "label: value" lines, with the same formatted
//! text as the table. Sorting, filters, pagination, selection and activation
//! are those of the table (the same permutation and the same set of keys).
//!
//! The body is a `VirtualList` whose items are *strips* of cards: only the
//! visible strips (plus the overscan) are mounted; the grid paints the surface,
//! selection, checkbox and focus ring from the strip geometry.
//! Nothing changes at rest.
//!
//! Keyboard: arrows move from card to card (up/down skip a strip),
//! Home/End, PageUp/PageDown by screen, Enter activates, Space selects,
//! Ctrl+A selects the page. Screen reader: list with position items
//! "x of n" and the card content as the label.

use super::*;
use iron_controls::icon_button::{IconButtonVariant, Md3IconButton};
use md3_design::GridCardMetrics;

/// View of the data grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataGridView {
    /// Rows and columns (default).
    #[default]
    Table,
    /// One card per row, in a responsive grid.
    Cards,
}

/// Built-in minimum width of a card, in dp. The cards read the theme's
/// `ComponentMetrics::grid_card` group.
pub const CARD_MIN_DP: f32 = 280.0;
/// Built-in space between cards (and at the edges), in dp. The cards read
/// the theme's `ComponentMetrics::grid_card` group.
pub const CARD_GAP_DP: f32 = 12.0;
/// At most this many "label: value" lines per card.
const CARD_MAX_LINES: usize = 8;
const TABLE_ICON: &str = "M21 8H3V4h18v4zm0 2H3v4h18v-4zm0 6H3v4h18v-4z";
const CARDS_ICON: &str = "M3 3v8h8V3H3zm6 6H5V5h4v4zm-6 4v8h8v-8H3zm6 6H5v-4h4v4zm4-16v8h8V3h-8zm6 6h-4V5h4v4zm-6 4v8h8v-8h-8zm6 6h-4v-4h4v4z";

/// Geometry and content of the cards (shared with the strip provider).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct CardSpec {
    pub(super) cols: usize,
    pub(super) card_w: f32,
    pub(super) card_h: f32,
    /// Data column of the title.
    pub(super) title: Option<usize>,
    /// Data columns of the "label: value" lines.
    pub(super) lines: Vec<usize>,
    /// Space reserved to the right of the title (checkbox).
    pub(super) reserve: f32,
}

impl Default for CardSpec {
    fn default() -> Self {
        Self {
            cols: 1,
            card_w: GridCardMetrics::MATERIAL3.min_width,
            card_h: 2.0 * GridCardMetrics::MATERIAL3.padding + GridCardMetrics::MATERIAL3.title,
            title: None,
            lines: Vec::new(),
            reserve: 0.0,
        }
    }
}

impl GridData {
    /// Title and "label: value" lines of the card at position `view` of the page.
    pub(super) fn card_content(&self, view: usize) -> Option<(String, Vec<(String, String)>)> {
        if let Some(g) = self.group_at(view) {
            return Some((g.label.clone(), Vec::new()));
        }
        let row = self.row_at(view)?;
        let title = self
            .card
            .title
            .map(|dc| self.cell_text(row, dc))
            .unwrap_or_default();
        let lines = self
            .card
            .lines
            .iter()
            .filter_map(|dc| {
                let column = self.columns.get(*dc)?;
                Some((column.title.clone(), self.cell_text(row, *dc)))
            })
            .collect();
        Some((title, lines))
    }
}

/// A mounted card: text only (the surface is painted by the grid).
#[derive(Debug)]
pub(super) struct GridCard {
    id: WidgetId,
    style: FlexDivStyle,
    title: String,
    lines: Vec<(String, String)>,
    reserve: f32,
    metrics: UiMetrics,
    retained: Retained,
}

impl Widget for GridCard {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        if let Some(node) = self.retained.recall(engine, ctx, &self.style, 0) {
            return node;
        }
        self.metrics = ctx.ui_metrics;
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained
            .record(engine, start, node, ctx, &self.style, 0)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let g = self.metrics.components().grid_card;
        let x = rect.x + g.padding;
        let inner_w = (rect.width - 2.0 * g.padding).max(0.0);
        let title_style = self.metrics.type_style(TypeRole::TitleMedium);
        let title = LayoutRect::new(x, rect.y + g.padding, inner_w, g.title);
        let title_clip =
            LayoutRect::new(x, title.y, (inner_w - self.reserve).max(0.0), title.height);
        if !self.title.is_empty() {
            out.push(styled_label_command(
                &self.title,
                x,
                title,
                &title_style,
                s.on_surface,
                clip.intersect(title_clip),
            ));
        }
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        let mut y = title.y + g.title;
        for (label, value) in &self.lines {
            let line = LayoutRect::new(x, y, inner_w, g.line);
            let line_clip = clip.intersect(line);
            let label = format!("{label}: ");
            let label_w = styled_text_width(&label, &body);
            out.push(styled_label_command(
                &label,
                x,
                line,
                &body,
                s.on_surface_variant,
                line_clip,
            ));
            if !value.is_empty() {
                out.push(styled_label_command(
                    value,
                    x + label_w,
                    line,
                    &body,
                    s.on_surface,
                    line_clip,
                ));
            }
            y += g.line;
        }
    }
}

/// Strips of cards for the body's `VirtualList`.
pub(super) struct CardLines {
    pub(super) data: Rc<RefCell<GridData>>,
}

impl VirtualItemProvider for CardLines {
    fn len(&self) -> usize {
        let data = self.data.borrow();
        data.page.len().div_ceil(data.card.cols.max(1))
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let data = self.data.borrow();
        let g = data.card_m;
        let spec = &data.card;
        let cols = spec.cols.max(1);
        let mut line = FlexContainer::row();
        line.style.width = CssValue::Percent(100.0);
        line.style.height = CssValue::Percent(100.0);
        line.style.padding_left = CssValue::Dp(g.gap);
        line.style.padding_top = CssValue::Dp(g.gap * 0.5);
        line.style.gap_col = CssValue::Dp(g.gap);
        for k in 0..cols {
            let view = index * cols + k;
            let Some((title, lines)) = data.card_content(view) else {
                break;
            };
            let mut style = FlexDivStyle::col();
            style.width = CssValue::Dp(spec.card_w);
            style.height = CssValue::Dp(spec.card_h);
            style.flex_shrink = 0.0;
            line.add_child(GridCard {
                id: WidgetId::next(),
                style,
                title,
                lines,
                reserve: spec.reserve,
                metrics: UiMetrics::default(),
                retained: Retained::new(),
            });
        }
        Box::new(line)
    }
    fn accessibility_summary(&self, _index: usize) -> String {
        String::new()
    }
}

impl Md3DataGrid {
    // ------------------------------------------------------------ builders

    /// Initial view: table (default) or cards.
    pub fn with_view(mut self, view: DataGridView) -> Self {
        self.set_view(view);
        self
    }

    /// Bar with the "table" and "cards" buttons (and, in cards, the sort
    /// menu), for the user to switch the view.
    pub fn with_view_toggle(mut self, toggle: bool) -> Self {
        self.view_toggle = toggle;
        self.rebuild_keep_page();
        self
    }

    /// With `true`, the grid shows cards in the `Compact` window class
    /// (< 600 dp), whatever the requested view. Default `false`.
    pub fn with_responsive_cards(mut self, responsive: bool) -> Self {
        self.responsive_cards = responsive;
        self.rebuild_keep_page();
        self
    }

    /// Column (id) used as the card title; default: the first visible one.
    pub fn with_card_title_column(mut self, column: &str) -> Self {
        self.card_title = self.dc_of(column);
        self.rebuild_keep_page();
        self
    }

    // ------------------------------------------------------------- reading

    /// View shown now (the requested one, or cards through the responsive mode).
    pub fn view(&self) -> DataGridView {
        if self.built_cards {
            DataGridView::Cards
        } else {
            DataGridView::Table
        }
    }

    /// View requested by [`Md3DataGrid::set_view`] (without the responsive mode).
    pub fn requested_view(&self) -> DataGridView {
        self.view
    }

    /// Switches the view, keeping page, selection, sorting, filters and focus.
    pub fn set_view(&mut self, view: DataGridView) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.rebuild_keep_page();
        announce(
            match self.view() {
                DataGridView::Table => self.strings.grid_view_table,
                DataGridView::Cards => self.strings.grid_view_cards,
            },
            AccessibleLive::Polite,
        );
    }

    /// Cards per strip in the last layout.
    pub fn card_columns(&self) -> usize {
        self.data.borrow().card.cols
    }

    /// Cards mounted now (diagnostics: only the visible strips).
    pub fn mounted_card_count(&self) -> usize {
        if !self.built_cards {
            return 0;
        }
        let Some(list) = self.body() else {
            return 0;
        };
        list.children().first().map_or(0, |content| {
            content
                .children()
                .iter()
                .map(|row| {
                    row.children()
                        .first()
                        .map_or(0, |line| line.children().len())
                })
                .sum()
        })
    }

    /// Title and "label: value" lines of the card at position `view` of the page.
    pub fn card_content(&self, view: usize) -> Option<(String, Vec<(String, String)>)> {
        self.data.borrow().card_content(view)
    }

    /// Focused card (position in the page).
    pub fn focused_card(&self) -> usize {
        self.card_focus
    }

    /// Moves focus to the card `view` of the page (and brings it into view).
    pub fn focus_card_at(&mut self, view: usize) {
        let n = self.page_range().len();
        self.card_focus = view.min(n.saturating_sub(1));
        self.focus_row = if n == 0 { 0 } else { self.card_focus + 1 };
        self.remember_focus_key();
        let line = self.card_focus / self.card_columns().max(1);
        if self.built_cards {
            if let Some(list) = self.body_mut() {
                list.focus_item(line);
            }
        }
        self.ensure_card_ids();
    }

    /// Rectangle of the card `view` of the page on screen (if the strip exists).
    pub fn card_rect(&self, view: usize) -> Option<LayoutRect> {
        if !self.built_cards {
            return None;
        }
        let list = self.body()?;
        let data = self.data.borrow();
        let gap = data.card_m.gap;
        let spec = &data.card;
        let cols = spec.cols.max(1);
        if view >= data.page.len() {
            return None;
        }
        let line = list.item_rect(view / cols);
        let k = (view % cols) as f32;
        Some(LayoutRect::new(
            line.x + gap + k * (spec.card_w + gap),
            line.y + gap * 0.5,
            spec.card_w,
            spec.card_h,
        ))
    }

    /// Ids of the "table" and "cards" buttons of the bar (tests and automation).
    #[doc(hidden)]
    pub fn view_toggle_ids(&self) -> Option<(WidgetId, WidgetId)> {
        self.toggle_ids
    }

    // ---------------------------------------------------------- structure

    /// The view the content should have now.
    pub(super) fn wants_cards(&self) -> bool {
        self.view == DataGridView::Cards || (self.responsive_cards && self.compact)
    }

    /// Rebuilds the content keeping page and focus (view or metrics
    /// change).
    pub(super) fn rebuild_keep_page(&mut self) {
        let page = self.paginator().map(Md3Paginator::pagination);
        let was_cards = self.built_cards;
        let focus = if was_cards {
            (self.card_focus + 1, self.focus_col)
        } else {
            (self.focus_row, self.focus_col)
        };
        self.rebuild();
        if let (Some(old), Some(p)) = (page, self.paginator_mut()) {
            p.set_page_size(old.page_size());
            p.set_page(old.page());
        }
        self.update_page();
        self.after_data_change();
        let rows = self.page_range().len();
        self.focus_row = focus.0.min(rows);
        self.focus_col = focus.1.min(self.total_cols().saturating_sub(1));
        self.card_focus = self.focus_row.saturating_sub(1);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Content of the card view: `[body, pager?]` (the bar is added
    /// later, in `rebuild`).
    pub(super) fn rebuild_cards(&mut self) {
        self.resolve_columns();
        self.update_card_spec();
        self.content = vec![self.build_cards_body()];
        self.parked = None;
        self.body_state = BodyState::Rows;
        if let Some((size, sizes)) = self.paginated.clone() {
            let locale = self.data.borrow().locale;
            let paginator = Md3Paginator::new(Pagination::new(size, self.visible_row_count()))
                .with_page_sizes(sizes)
                .with_locale(locale);
            self.content.push(Box::new(paginator));
        }
    }

    pub(super) fn build_cards_body(&self) -> Box<dyn Widget> {
        let h = self.data.borrow().card.card_h + self.metrics.components().grid_card.gap;
        let mut list = VirtualList::new(
            CardLines {
                data: self.data.clone(),
            },
            ItemExtent::Fixed(h),
        )
        .with_focusable(false)
        .with_roles(AccessibilityRole::List, AccessibilityRole::ListItem);
        list.style.height = CssValue::Auto;
        list.style.flex_grow = 1.0;
        list.style.flex_shrink = 1.0;
        Box::new(list)
    }

    /// Recomputes columns, widths and card content; `true` if it changed.
    pub(super) fn update_card_spec(&mut self) -> bool {
        let spec = {
            let data = self.data.borrow();
            let visible: Vec<usize> = data.grid_cols.iter().filter_map(|gc| *gc).collect();
            let title = self
                .card_title
                .filter(|dc| visible.contains(dc))
                .or_else(|| visible.first().copied());
            let lines: Vec<usize> = visible
                .iter()
                .copied()
                .filter(|dc| Some(*dc) != title)
                .take(CARD_MAX_LINES)
                .collect();
            let g = self.metrics.components().grid_card;
            let w = if self.viewport_w > 0.0 {
                self.viewport_w
            } else {
                g.min_width + 2.0 * g.gap
            };
            let cols = (((w - g.gap) / (g.min_width + g.gap)).floor() as usize).max(1);
            let card_w = ((w - g.gap * (cols as f32 + 1.0)) / cols as f32).max(48.0);
            let card_h = 2.0 * g.padding + g.title + lines.len() as f32 * g.line;
            CardSpec {
                cols,
                card_w: card_w.floor(),
                card_h,
                title,
                lines,
                reserve: if self.checkbox() { g.check } else { 0.0 },
            }
        };
        let mut data = self.data.borrow_mut();
        if data.card == spec {
            return false;
        }
        data.card = spec;
        true
    }

    /// View bar: sort menu (in cards) and the two buttons.
    pub(super) fn build_toolbar(&mut self) -> Box<dyn Widget> {
        let cards = self.built_cards;
        let s = self.strings;
        let mut bar = FlexContainer::row();
        bar.style.width = CssValue::Percent(100.0);
        bar.style.height = CssValue::Dp(self.metrics.components().grid_card.toolbar);
        bar.style.flex_shrink = 0.0;
        bar.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        bar.style.justify_content = Some(iron_engine_core::layout::JustifyContent::FlexEnd);
        bar.style.padding_left = CssValue::Dp(8.0);
        bar.style.padding_right = CssValue::Dp(8.0);
        bar.style.gap_col = CssValue::Dp(4.0);
        if cards {
            let items: Vec<Md3MenuItem> = self
                .columns
                .iter()
                .enumerate()
                .filter(|(dc, c)| c.sortable && !self.hidden.get(*dc).copied().unwrap_or(false))
                .map(|(dc, c)| {
                    let mark = match self.sort.iter().find(|(col, _)| *col == dc) {
                        Some((_, SortDirection::Ascending)) => " ↑",
                        Some((_, SortDirection::Descending)) => " ↓",
                        None => "",
                    };
                    Md3MenuItem::new(dc.to_string(), format!("{}{mark}", c.title))
                })
                .collect();
            if !items.is_empty() {
                let queue = self.commands.clone();
                bar.add_child(
                    Md3MenuButton::new(s.grid_sort_menu, items)
                        .with_variant(ButtonVariant::Text)
                        .with_accessible_label(s.grid_sort_menu)
                        .with_on_selected(move |id| {
                            if let Ok(dc) = id.parse::<usize>() {
                                iron_engine_core::core::reentrancy::with_mut(
                                    &queue,
                                    "data_grid.sort_menu",
                                    |q| q.push(GridCommand::SortBy(dc)),
                                );
                            }
                        }),
                );
            }
        }
        let button = |icon: &'static str, name: &str, selected: bool, view: DataGridView| {
            let queue = self.commands.clone();
            Md3IconButton::new(icon, name)
                .with_variant(IconButtonVariant::Standard)
                .with_tooltip(name)
                .toggleable(None)
                .with_selected(selected)
                .with_on_click(move || {
                    iron_engine_core::core::reentrancy::with_mut(
                        &queue,
                        "data_grid.view_toggle",
                        |q| {
                            q.push(GridCommand::View(view));
                        },
                    );
                })
        };
        let table = button(TABLE_ICON, s.grid_view_table, !cards, DataGridView::Table);
        let card = button(CARDS_ICON, s.grid_view_cards, cards, DataGridView::Cards);
        self.toggle_ids = Some((table.id, card.id));
        bar.add_child(table);
        bar.add_child(card);
        self.toolbar_id = Some(bar.id());
        Box::new(bar)
    }

    pub(super) fn toolbar_index(&self) -> Option<usize> {
        let id = self.toolbar_id?;
        self.content.iter().position(|c| c.id() == id)
    }

    /// Rebuilds the bar (the sort menu shows the current direction).
    pub(super) fn refresh_toolbar(&mut self) {
        let Some(i) = self.toolbar_index() else {
            return;
        };
        let bar = self.build_toolbar();
        if let Some(slot) = self.content.get_mut(i) {
            *slot = bar;
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    // --------------------------------------------------------- accessibility

    /// Ids of the visible cards and the focused one (the others are discarded).
    pub(super) fn ensure_card_ids(&mut self) {
        let keys: Vec<u64> = self
            .visible_cards()
            .chain(std::iter::once(self.card_focus))
            .filter_map(|v| self.row_key(v))
            .collect();
        if self.row_ids.len() > keys.len() {
            self.row_ids.retain(|k, _| keys.contains(k));
        }
        for key in keys {
            self.row_ids.entry(key).or_insert_with(WidgetId::next);
        }
    }

    /// Cards of the page that appear in the body viewport.
    pub(super) fn visible_cards(&self) -> Range<usize> {
        if !self.built_cards {
            return 0..0;
        }
        let cols = self.card_columns().max(1);
        let lines = self.visible_rows();
        let n = self.page_range().len();
        (lines.start * cols).min(n)..(lines.end * cols).min(n)
    }

    /// Label of a card for screen readers.
    fn card_label(&self, view: usize) -> String {
        let Some((title, lines)) = self.card_content(view) else {
            return String::new();
        };
        let mut label = title;
        for (k, v) in lines {
            if !label.is_empty() {
                label.push_str(", ");
            }
            label.push_str(&k);
            label.push_str(": ");
            label.push_str(&v);
        }
        label
    }

    pub(super) fn card_nodes(&self, out: &mut Vec<AccessibleNode>) {
        if self.body_state != BodyState::Rows {
            return;
        }
        let total = self.data.borrow().view_len();
        let start = self.page_range().start;
        let vp = self.body().map(VirtualList::viewport).unwrap_or_default();
        let focus = std::iter::once(self.card_focus).filter(|f| !self.visible_cards().contains(f));
        for view in self.visible_cards().chain(focus) {
            let Some(key) = self.row_key(view) else {
                continue;
            };
            let Some(id) = self.row_ids.get(&key) else {
                continue;
            };
            let rect = self
                .card_rect(view)
                .map(|r| r.intersect(vp))
                .unwrap_or_default();
            out.push(
                AccessibleNode::new(*id, AccessibilityRole::ListItem, rect)
                    .with_label(self.card_label(view))
                    .with_position(start + view + 1, total)
                    .with_selected(self.selected.contains(&key)),
            );
        }
    }

    pub(super) fn cards_accessibility_node(&self, rect: LayoutRect) -> AccessibleNode {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::List, rect)
            .with_label(&self.label)
            .with_description(Some(self.count_text()))
            .with_focusable(true)
            .with_focused(self.focused)
            .with_busy(self.body_state == BodyState::Loading)
            .with_multiselectable(self.mode == ListSelection::Multi);
        if self.focused {
            node.active_descendant = self
                .row_key(self.card_focus)
                .and_then(|k| self.row_ids.get(&k).copied());
        }
        node
    }

    // ---------------------------------------------------------------- events

    /// Card under the pointer.
    pub(super) fn card_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.body()?;
        let vp = list.viewport();
        if !vp.contains_point(x, y) {
            return None;
        }
        let line = list.index_at_screen_y(y);
        let cols = self.card_columns().max(1);
        (0..cols)
            .map(|k| line * cols + k)
            .find(|v| self.card_rect(*v).is_some_and(|r| r.contains_point(x, y)))
    }

    /// Cards per screen (for PageUp/PageDown).
    fn cards_per_page(&self) -> usize {
        let cols = self.card_columns().max(1);
        let h = self.data.borrow().card.card_h + self.metrics.components().grid_card.gap;
        let lines = self.body().map_or(1, |l| {
            ((l.viewport().height / h.max(1.0)).floor() as usize).max(1)
        });
        lines * cols
    }

    pub(super) fn card_key(&mut self, key: KeyCode, ctrl: bool) -> EventResponse {
        let n = self.page_range().len();
        if n == 0 {
            return EventResponse::Ignored;
        }
        let cols = self.card_columns().max(1);
        let f = self.card_focus.min(n - 1);
        let target = match key {
            KeyCode::ArrowLeft => f.saturating_sub(1),
            KeyCode::ArrowRight => (f + 1).min(n - 1),
            KeyCode::ArrowUp => f.checked_sub(cols).unwrap_or(f),
            KeyCode::ArrowDown => {
                if f + cols < n {
                    f + cols
                } else {
                    f
                }
            }
            KeyCode::Home => 0,
            KeyCode::End => n - 1,
            KeyCode::PageDown => (f + self.cards_per_page()).min(n - 1),
            KeyCode::PageUp => f.saturating_sub(self.cards_per_page()),
            KeyCode::A if ctrl => {
                if self.mode == ListSelection::Multi
                    && self.select_all_state() != AccessibleToggled::True
                {
                    self.toggle_page_selection();
                }
                return EventResponse::Consumed;
            }
            KeyCode::Space => {
                self.toggle_row(f);
                return EventResponse::Consumed;
            }
            KeyCode::Enter => {
                self.activate_card(f);
                return EventResponse::Consumed;
            }
            _ => return EventResponse::Ignored,
        };
        self.focus_card_at(target);
        EventResponse::Consumed
    }

    fn activate_card(&mut self, view: usize) {
        if let Some((_, _, expanded)) = self.group_row(view) {
            self.set_group_expanded(view, !expanded);
            return;
        }
        if let (Some(row), Some(cb)) = (self.row_at(view), self.on_row_activate.clone()) {
            cb(row);
        }
    }

    /// Grid events in the card view (`None`: follows the common path).
    pub(super) fn card_event(&mut self, event: &DomEvent) -> Option<EventResponse> {
        Some(match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                self.focus_card_at(self.card_focus);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::KeyDown { key_code, ctrl, .. } => match KeyCode::from_vk(key_code) {
                Some(key) => self.card_key(key, ctrl),
                None => EventResponse::Ignored,
            },
            DomEventKind::Click => {
                let Some(view) = self.card_at(event.client_x, event.client_y) else {
                    return Some(EventResponse::Ignored);
                };
                self.focus_card_at(view);
                if self.group_row(view).is_some() {
                    self.activate_card(view);
                } else {
                    self.toggle_row(view);
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { .. } => {
                let hovered = self.card_at(event.client_x, event.client_y);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    self.note_item_state();
                    return Some(EventResponse::Handled);
                }
                EventResponse::Ignored
            }
            DomEventKind::PointerLeave if self.hovered.is_some() => {
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let view = self
                    .visible_cards()
                    .chain(std::iter::once(self.card_focus))
                    .find(|v| {
                        self.row_key(*v)
                            .and_then(|k| self.row_ids.get(&k))
                            .is_some_and(|id| *id == target)
                    });
                let Some(view) = view else {
                    return Some(EventResponse::Ignored);
                };
                self.focus_card_at(view);
                if activate {
                    self.toggle_row(view);
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerDown { .. }
            | DomEventKind::PointerUp { .. }
            | DomEventKind::PointerCancel
            | DomEventKind::Wheel { .. } => EventResponse::Ignored,
            _ => return None,
        })
    }

    // --------------------------------------------------------------- painting

    pub(super) fn render_cards(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let Some(list) = self.body() else {
            return;
        };
        if self.body_state != BodyState::Rows {
            return;
        }
        let view = list.viewport().intersect(clip);
        let cols = self.card_columns().max(1);
        let n = self.page_range().len();
        for line in list.mounted_range() {
            for v in (line * cols..(line + 1) * cols).take_while(|v| *v < n) {
                let Some(r) = self.card_rect(v) else {
                    continue;
                };
                if r.intersect(view).is_empty() {
                    continue;
                }
                let selected = self.is_row_selected(v);
                let group = self.data.borrow().group_at(v).is_some();
                use iron_controls::widget_kit::style::{paint_surface, resolve, StyleOverride};
                use md3_design::app_style::{BorderRole, FillRole, StyleSlot};
                // The selected and group states pick another role of the same slot.
                let local = if selected {
                    StyleOverride {
                        fill: Some(FillRole::SecondaryContainer),
                        border: Some((BorderRole::Transparent, 0.0)),
                        ..StyleOverride::NONE
                    }
                } else if group {
                    StyleOverride {
                        fill: Some(FillRole::Container),
                        ..StyleOverride::NONE
                    }
                } else {
                    StyleOverride::NONE
                };
                // What the instance sets at rest for the cards goes over the
                // role; the fill of a selected card stays, so it still reads.
                let own = &self.card_style;
                let local = StyleOverride {
                    corner: own.corner,
                    radii: own.radii,
                    fill: if selected {
                        local.fill
                    } else {
                        own.fill.or(local.fill)
                    },
                    border: own.border.or(local.border),
                    material: own.material,
                    elevation: own.elevation,
                    states: local.states,
                    ripple: own.ripple,
                };
                let mut look = resolve(theme, StyleSlot::DataGridCard, &local, r.height);
                let mix = self.item_mix(theme, v, r.height);
                mix.apply(&mut look);
                let mut card = paint_surface(theme, &look, r, view.intersect(r), 1.0);
                let hover = if self.hovered == Some(v) {
                    theme.state_layers().hover
                } else {
                    0.0
                };
                if !mix.is_empty() {
                    card.state_color =
                        state_layer(mix.layer_color(s.on_surface), mix.layer_opacity(hover));
                } else if self.hovered == Some(v) {
                    card.state_color = state_layer(s.on_surface, hover);
                }
                out.push(card);
                if self.checkbox() && !group {
                    let state = AccessibleToggled::from(selected);
                    self.draw_checkbox(self.card_check_rect(r), view, state, theme, out);
                }
            }
        }
    }

    fn card_check_rect(&self, card: LayoutRect) -> LayoutRect {
        let g = self.metrics.components().grid_card;
        LayoutRect::new(
            card.x + card.width - g.padding * 0.5 - g.check,
            card.y + g.padding - (g.check - g.title) * 0.5,
            g.check,
            g.check,
        )
    }

    pub(super) fn render_cards_text(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.checkbox() || self.body_state != BodyState::Rows {
            return;
        }
        let Some(list) = self.body() else {
            return;
        };
        let view = list.viewport().intersect(clip);
        let color = theme.scheme().on_primary.to_linear_f32_rgba();
        for v in self.visible_cards() {
            if !self.is_row_selected(v) {
                continue;
            }
            let Some(r) = self.card_rect(v) else {
                continue;
            };
            let cell = self.card_check_rect(r);
            out.push(TextDrawCommand::vector_path(
                CHECK_PATH,
                cell.x + (cell.width - self.metrics.components().data_grid.check) * 0.5,
                cell.y + (cell.height - self.metrics.components().data_grid.check) * 0.5,
                self.metrics.components().data_grid.check as u32,
                color,
                view.to_array(),
            ));
        }
    }

    pub(super) fn render_cards_raised(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // Focus-visible.
        if !self.focused
            || !iron_engine_core::core::interaction::focus_visible()
            || self.body_state != BodyState::Rows
        {
            return;
        }
        let (Some(list), Some(r)) = (self.body(), self.card_rect(self.card_focus)) else {
            return;
        };
        let bounds = list.viewport().intersect(clip);
        if r.intersect(bounds).is_empty() {
            return;
        }
        out.push(
            iron_controls::widget_kit::expressive_support::focus_ring_instance(
                r,
                bounds,
                md3_design::tokens::CornerRole::Medium,
                theme,
            ),
        );
    }
}
