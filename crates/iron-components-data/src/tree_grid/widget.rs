//! Structure of the `Md3TreeGrid` and the widget implementation.

use super::*;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::prop::Bind;
use iron_engine_core::layout::engine::LayoutBoxes;

pub(super) type NodeBool = Rc<dyn Fn(NodeId, bool)>;
pub(super) type NodeOnly = Rc<dyn Fn(NodeId)>;
pub(super) type NodeCheck = Rc<dyn Fn(NodeId, CheckState)>;

/// Material 3 treegrid (see the module).
pub struct Md3TreeGrid {
    pub(super) id: WidgetId,
    /// Style of the grid container (height, margins, etc.).
    pub style: FlexDivStyle,
    /// `[header, body]`, plus the paginator with pagination.
    pub(super) content: Vec<Box<dyn Widget>>,
    pub(super) shared: Rc<RefCell<TreeShared>>,
    pub(super) cols: Rc<RefCell<GridCols>>,
    pub(super) sort: Option<(usize, SortDirection)>,
    pub(super) row_nav: bool,
    /// Focus on the header (otherwise on row `shared.focus`).
    pub(super) on_header: bool,
    pub(super) focus_col: usize,
    pub(super) hovered: Option<usize>,
    /// State style of the rows set on this grid.
    pub(super) item_style: iron_controls::widget_kit::style::StyleOverride,
    /// Style change of the hovered or keyboard-current row (a visible row
    /// index).
    pub(super) rows_fade: iron_controls::widget_kit::state_fade::ItemFade<usize>,
    /// Type-ahead over the labels of the tree column.
    pub(super) type_ahead: TypeAhead,
    pub(super) header_ids: Vec<WidgetId>,
    pub(super) row_ids: HashMap<u64, WidgetId>,
    pub(super) cell_ids: HashMap<(u64, usize), WidgetId>,
    pub(super) col_rects: Vec<LayoutRect>,
    pub(super) header_rect: LayoutRect,
    pub(super) label: String,
    /// The label's source when it is a signal or a computed value.
    pub(super) label_bind: Option<Bind<String>>,
    pub(super) metrics: UiMetrics,
    pub(super) row_height: f32,
    pub(super) header_height: f32,
    pub(super) reduced: bool,
    pub(super) wake: Option<HostWake>,
    pub(super) on_expand: Option<NodeBool>,
    pub(super) on_select: Option<NodeBool>,
    pub(super) on_activate: Option<NodeOnly>,
    pub(super) on_check: Option<NodeCheck>,
    /// The grid's own node only stacks `content` (style, CSS context
    /// and the child ids are the whole key).
    pub(super) retained: RetainedContainer,
    /// Requested height mode (`None` = metrics default).
    pub(super) row_height_mode: Option<RowHeight>,
    /// The window is a touch one (size class Compact): rows are at
    /// least a touch target tall.
    pub(super) touch: bool,
    /// Page size and offered sizes (`None`: no paginator).
    pub(super) paginated: Option<(usize, Vec<usize>)>,
    /// `Md3Paginator::change_count` last seen (the owner syncs).
    pub(super) paginator_changes: u64,
    /// Anchor of Shift ranges (a visible row index).
    pub(super) anchor: Option<usize>,
    /// Thumb drag of the horizontal scrollbar: (pointer x at the
    /// press, scroll at the press).
    pub(super) h_drag: Option<(f32, f32)>,
    /// Drag and drop enabled; told after every move.
    pub(super) drop: Option<DropCallback>,
    /// The press that may be (or is) a drag.
    pub(super) drag: Option<TreeDragState>,
    /// The click that follows a drop must not select.
    pub(super) suppress_click: bool,
    /// Writable signal of the expanded nodes (see `with_expanded`): the grid
    /// writes each change of the expansion and applies each change of the signal.
    pub(super) expanded_bind: Option<Bind<Vec<NodeId>>>,
    /// Expanded nodes, sorted, as last written to or read from `expanded_bind`.
    pub(super) expanded_written: Vec<NodeId>,
    /// Column filters by column id, in the order they were set.
    pub(super) filters: Vec<(String, crate::data_grid_model::ColumnFilter)>,
    /// The open cell editor (its holder is the last of `content`).
    pub(super) editing: Option<TreeEditSession>,
    pub(super) on_cell_edit: Option<CellEditCallback>,
    /// The grid's own box (the editor holder is placed inside it).
    pub(super) grid_rect: LayoutRect,
    /// Box of the editor's field.
    pub(super) editor_rect: Option<LayoutRect>,
    /// The wheel scrolled with the editor open; follow it on the next tick.
    pub(super) editor_follow: bool,
}

impl std::fmt::Debug for Md3TreeGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TreeGrid")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("rows", &self.visible_len())
            .field("sort", &self.sort)
            .finish_non_exhaustive()
    }
}

impl Md3TreeGrid {
    crate::virtual_widgets::item_style_builders!(
        item_style,
        with_item_style,
        set_item_style,
        "the rows"
    );

    /// The visible row the keyboard is on while the focus shows.
    fn current_row(&self) -> Option<usize> {
        let s = self.shared.borrow();
        (s.focused && !self.on_header && iron_engine_core::core::interaction::focus_visible())
            .then_some(s.focus)
    }

    /// The interaction state the style of the visible row `row` follows.
    fn row_state(&self, row: usize) -> md3_design::app_style::InteractionState {
        let (selected, disabled) = {
            let s = self.shared.borrow();
            s.rows.get(row).map_or((false, false), |r| {
                (s.selected.contains(&r.id), s.provider.is_disabled(r.id))
            })
        };
        crate::virtual_widgets::item_state(
            md3_design::app_style::InteractionState::REST.selected(selected),
            disabled,
            self.hovered == Some(row),
            self.current_row() == Some(row),
        )
    }

    /// The row the style change follows: the hovered one, else the
    /// keyboard-current one.
    fn hot_row(&self) -> Option<(usize, md3_design::app_style::InteractionState)> {
        let row = self.hovered.or_else(|| self.current_row())?;
        Some((row, self.row_state(row)))
    }

    /// Schedules a tick when the rows have state patches, so their style
    /// follows a change of hover, focus or selection.
    fn note_row_state(&mut self) {
        if self.rows_fade.is_styled() {
            self.retained.mark(Dirty::PAINT);
        }
    }
}

impl Widget for Md3TreeGrid {
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.content)
    }
    /// `tick` polls replies and moves chevrons/spinner (`motion_idle`) and
    /// ticks the header and body.
    fn tick_idle(&self) -> bool {
        self.expanded_bind.as_ref().is_none_or(|b| !b.has_pending())
            && !self.drag.is_some_and(|d| d.active)
            && self.shared.borrow().motion_idle(self.reduced)
            && self.retained.idle(&self.content)
    }
    /// Header, focus, hover and sort visuals change without marks: paint
    /// every frame, as before the grid had dirty flags.
    fn retains_paint(&self) -> bool {
        false
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.shared.borrow_mut().set_motion(&ctx.motion);
        let touch = ctx.size_class() == iron_engine_core::css::WindowSizeClass::Compact;
        if ctx.ui_metrics != self.metrics || touch != self.touch {
            self.touch = touch;
            self.metrics = ctx.ui_metrics;
            {
                let mut s = self.shared.borrow_mut();
                s.metrics = ctx.ui_metrics;
                s.indent = ctx.ui_metrics.components().tree_indent;
            }
            self.apply_row_height();
            self.header_height = self.metrics.row_height(56.0, 20.0, 18.0);
            let offset = self.body().map_or(0.0, VirtualList::scroll_offset);
            self.rebuild(offset);
            self.focus_body();
        }
        if self.rows_fade.sync(
            md3_design::app_style::StyleSlot::DataRow,
            &self.item_style,
            ctx,
        ) {
            self.retained.mark(Dirty::PAINT);
        }
        let mut style = self.style.clone();
        style.min_height = CssValue::Dp(0.0);
        // Column geometry is computed left to right, like the
        // data grid, so the rows must not be mirrored by the engine.
        style.layout_direction = iron_engine_core::layout::Direction::Ltr;
        let key = RetainedContainer::children_key(&self.content);
        if self.retained.clean(&self.content) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let children: Vec<iron_engine_core::layout::NodeId> = self
            .content
            .iter_mut()
            .map(|c| c.laid_out(engine, ctx))
            .collect();
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &children);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }

    /// Rows, cells and headers are virtual nodes of the treegrid; the
    /// paginator is a real child.
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        self.content.iter().skip(2).map(AsRef::as_ref).collect()
    }

    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        for child in self.content.iter().skip(2) {
            if visit(child.as_ref()).is_break() {
                return;
            }
        }
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.h_drag.is_some() || self.drag.is_some_and(|d| d.active) {
            return Some(self.id);
        }
        self.content.iter().find_map(|c| c.active_capture_widget())
    }

    fn set_wakeup_notifier(&mut self, wake: HostWake) {
        Bind::wake(self.expanded_bind.as_ref(), &wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
        self.shared.borrow().notify.set_host(wake.clone());
        self.wake = Some(wake.clone());
        for child in &mut self.content {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        {
            let mut s = self.shared.borrow_mut();
            for spring in s.chevrons.values_mut() {
                spring.set_reduced_motion(reduced);
            }
            s.chevrons.retain(|_, spring| spring.is_active());
        }
        self.rows_fade.set_reduced_motion(reduced);
        for child in &mut self.content {
            child.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.label = label;
        }
        let mut active = self.sync_bind();
        // Replies wake the host through the shared notifier: poll only then.
        let arrived = self.shared.borrow().notify.take();
        let changed = if arrived {
            self.shared.borrow_mut().poll_nodes()
        } else {
            Vec::new()
        };
        if !changed.is_empty() {
            self.after_nodes_changed(&changed);
            active = true;
        }
        let reduced = self.reduced;
        active |= self.shared.borrow_mut().tick_motion(dt, reduced);
        for child in &mut self.content {
            active |= tick_child(child.as_mut(), dt);
        }
        active |= self.drag_tick(dt);
        if std::mem::take(&mut self.editor_follow) {
            self.follow_editor();
        }
        let hot = if self.rows_fade.is_styled() {
            self.hot_row()
        } else {
            None
        };
        if self.rows_fade.tick(|| hot, dt) {
            self.retained.mark(Dirty::PAINT);
            active = true;
        }
        active
    }

    /// The header width of this pass resolves the column widths
    /// and the column window (another pass when they change).
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut changed = false;
        for child in &mut self.content {
            changed |= child.prepare_layout(boxes);
        }
        if !self.has_horizontal_scroll() {
            return changed;
        }
        let Some(r) = self
            .content
            .first()
            .and_then(|h| boxes.get(&h.id()))
            .copied()
        else {
            return changed;
        };
        if (r.width - self.header_rect.width).abs() > 0.5 {
            self.header_rect = r;
            self.resolve_h_widths();
            self.sync_h_window(true);
            self.remount_h();
            self.compute_h_rects();
            changed = true;
        }
        changed
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        for child in &mut self.content {
            child.update_layout_boxes(boxes);
        }
        if let Some(header) = self.content.first() {
            self.header_rect = boxes.get(&header.id()).copied().unwrap_or_default();
            self.col_rects = header
                .children()
                .iter()
                .map(|c| boxes.get(&c.id()).copied().unwrap_or_default())
                .collect();
        }
        // With horizontal scroll the header holds one band; the
        // column rects come from the resolved widths and the offset.
        self.compute_h_rects();
        self.ensure_ids();
        self.grid_rect = boxes.get(&self.id).copied().unwrap_or_default();
        if let Some(field) = self.editing.as_ref().map(|s| s.field) {
            self.editor_rect = boxes.get(&field).copied();
            self.place_editor();
        }
    }

    fn render(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let sc = theme.scheme();
        let row_hover = theme.state_layers().hover;
        let h = self.header_rect;
        out.push(GpuPrimitiveInstance {
            bounds: h.to_array(),
            clip_bounds: clip.intersect(h).to_array(),
            bg_color: sc.surface_container_low.to_linear_f32_rgba(),
            ..Default::default()
        });
        let divider = |r: LayoutRect| LayoutRect::new(r.x, r.y + r.height - 1.0, r.width, 1.0);
        let line = divider(h);
        out.push(GpuPrimitiveInstance {
            bounds: line.to_array(),
            clip_bounds: clip.intersect(line).to_array(),
            bg_color: sc.outline_variant.to_linear_f32_rgba(),
            ..Default::default()
        });
        let Some(list) = self.body() else {
            return;
        };
        let s = self.shared.borrow();
        let view = list.viewport().intersect(clip);
        let start = self.cols.borrow().page_start();
        for i in list.mounted_range() {
            let row = list.item_rect(i);
            if row.intersect(view).is_empty() {
                continue;
            }
            let visible = start + i;
            let selected = s
                .rows
                .get(visible)
                .is_some_and(|r| s.selected.contains(&r.id));
            let hovered = self.hovered == Some(visible);
            let mix = self.rows_fade.mix(
                theme,
                md3_design::app_style::StyleSlot::DataRow,
                &self.item_style,
                row.height,
                visible,
                || self.row_state(visible),
            );
            if crate::virtual_widgets::item_is_styled(&mix, &self.item_style) {
                out.push(crate::virtual_widgets::styled_item(
                    theme,
                    md3_design::app_style::StyleSlot::DataRow,
                    &self.item_style,
                    &mix,
                    row,
                    view.intersect(row),
                    crate::virtual_widgets::ItemRest {
                        selected,
                        radii: [0.0; 4],
                        fill: if selected {
                            sc.secondary_container
                        } else {
                            sc.secondary_container.with_alpha(0)
                        },
                        layer: (sc.on_surface, if hovered { row_hover } else { 0.0 }),
                    },
                ));
            } else if selected || hovered {
                out.push(GpuPrimitiveInstance {
                    bounds: row.to_array(),
                    clip_bounds: view.intersect(row).to_array(),
                    bg_color: if selected {
                        sc.secondary_container.to_linear_f32_rgba()
                    } else {
                        [0.0; 4]
                    },
                    state_color: if hovered {
                        state_layer(sc.on_surface, row_hover)
                    } else {
                        [0.0; 4]
                    },
                    ..Default::default()
                });
            }
            let line = divider(row);
            out.push(GpuPrimitiveInstance {
                bounds: line.to_array(),
                clip_bounds: view.intersect(line).to_array(),
                bg_color: sc.outline_variant.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        drop(s);
        // The cell being edited, outlined as in the data grid (error color
        // while the value is refused).
        if let Some(edit) = &self.editing {
            let cell = self
                .row_of(edit.node)
                .and_then(|row| self.cell_rect(Some(row), edit.col));
            if let Some(cell) = cell {
                let color = if edit.error.is_some() {
                    sc.error
                } else {
                    sc.primary
                };
                out.push(GpuPrimitiveInstance {
                    bounds: cell.to_array(),
                    clip_bounds: view.intersect(cell).to_array(),
                    border_color: color.to_linear_f32_rgba(),
                    notch_data: [0.0, 0.0, 2.0, 0.0],
                    ..Default::default()
                });
            }
        }
    }

    fn render_text(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let sc = theme.scheme();
        let style = self.metrics.type_style(TypeRole::TitleSmall);
        let h = self.header_rect;
        let cols = self.cols.borrow();
        for (c, column) in cols.columns.iter().enumerate() {
            let Some(cell) = self.col_rects.get(c) else {
                continue;
            };
            let cell = LayoutRect::new(cell.x, h.y, cell.width, h.height);
            let sorted = self.sort_of(c);
            let end = column.align == Some(CellAlign::End);
            let title_w = styled_text_width(&column.title, &style);
            let room = (cell.width
                - 2.0 * self.metrics.components().data_grid.cell_padding
                - self.metrics.components().data_grid.arrow
                - 4.0)
                .max(0.0);
            let (title_x, arrow_x) = if end {
                let tx = cell.x + cell.width
                    - self.metrics.components().data_grid.cell_padding
                    - title_w.min(room);
                (tx, tx - 4.0 - self.metrics.components().data_grid.arrow)
            } else {
                let tx = cell.x + self.metrics.components().data_grid.cell_padding;
                (tx, tx + title_w.min(room) + 4.0)
            };
            let text_clip = LayoutRect::new(
                cell.x + self.metrics.components().data_grid.cell_padding,
                cell.y,
                (cell.width - 2.0 * self.metrics.components().data_grid.cell_padding).max(0.0),
                cell.height,
            );
            out.push(styled_label_command(
                &column.title,
                title_x,
                cell,
                &style,
                if sorted.is_some() {
                    sc.on_surface
                } else {
                    sc.on_surface_variant
                },
                clip.intersect(text_clip),
            ));
            if let Some(d) = sorted {
                out.push(TextDrawCommand::vector_path(
                    arrow_path(angle_of(d)),
                    arrow_x,
                    cell.y + (cell.height - self.metrics.components().data_grid.arrow) * 0.5,
                    self.metrics.components().data_grid.arrow as u32,
                    sc.on_surface.to_linear_f32_rgba(),
                    clip.intersect(cell).to_array(),
                ));
            }
        }
    }

    /// The dragged row follows the pointer above the page.
    fn render_overlay(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.paint_drag(clip, theme, out);
    }

    /// The grid orders its horizontal bar and focus ring above its cells.
    fn is_stacking_context(&self) -> bool {
        true
    }

    /// Horizontal bar and focus ring cover the cells but stay in the base
    /// layer: a sibling painted later (a panel over the grid) covers them.
    fn render_raised(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.paint_h_thumb(clip, theme, out);
        let (focused, focus) = {
            let s = self.shared.borrow();
            (s.focused, s.focus)
        };
        // Focus-visible.
        if !focused || !iron_engine_core::core::interaction::focus_visible() {
            return;
        }
        let row = (!self.on_header).then_some(focus);
        if row.is_some_and(|r| !self.mounted_rows().contains(&r)) {
            return;
        }
        let ring = if self.row_nav && row.is_some() {
            self.row_rect(focus)
        } else {
            self.cell_rect(row, self.focus_col)
        };
        let Some(ring) = ring else {
            return;
        };
        let bounds = if row.is_none() {
            self.header_rect
        } else {
            self.body().map_or(clip, VirtualList::viewport)
        };
        if ring.intersect(bounds).is_empty() {
            return;
        }
        out.push(
            iron_controls::widget_kit::expressive_support::focus_ring_instance(
                ring.inset(1.0, 1.0),
                clip.intersect(bounds),
                md3_design::tokens::CornerRole::ExtraSmall,
                theme,
            ),
        );
    }

    fn render_overlay_text(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.paint_ghost_label(clip, theme, out);
    }

    fn ime_caret_area(&self, _rect: LayoutRect) -> Option<LayoutRect> {
        self.editor_widget()?.ime_caret_area(self.editor_rect?)
    }

    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.editor_widget()?.text_input_traits()
    }

    fn handle_event(&mut self, event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        // Focus, keys and clicks move the state the row style follows.
        if !matches!(event.kind, DomEventKind::PointerMove { .. }) {
            self.note_row_state();
        }
        // With the editor open the keys and the text are the editor's, as
        // in the data grid.
        if self.editing.is_some() {
            match event.kind {
                DomEventKind::KeyDown { .. } => return self.edit_key(event),
                DomEventKind::TextInput(_)
                | DomEventKind::ImePreedit(..)
                | DomEventKind::AccessibilitySetValue(_)
                | DomEventKind::AccessibilitySetSelection { .. }
                | DomEventKind::KeyUp { .. } => return self.forward_editor(event),
                DomEventKind::Blur => {
                    self.finish_edit();
                    self.shared.borrow_mut().focused = false;
                    return EventResponse::Handled;
                }
                DomEventKind::Wheel { .. } => self.editor_follow = true,
                DomEventKind::Click | DomEventKind::PointerDown { .. } => {
                    // A press outside the editor commits it first.
                    let inside = self
                        .editor_rect
                        .is_some_and(|r| r.contains_point(event.client_x, event.client_y));
                    if inside {
                        return self.forward_editor(event);
                    }
                    self.finish_edit();
                }
                _ => {}
            }
        }
        if self.has_horizontal_scroll() {
            if let Some(response) = self.h_thumb_pointer(event) {
                return response;
            }
        }
        if let Some(response) = self.drag_pointer(event) {
            return response;
        }
        match event.kind {
            DomEventKind::Click if std::mem::take(&mut self.suppress_click) => {
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::Escape,
                ..
            } if self.drag.is_some() => {
                self.abandon_drag();
                EventResponse::Consumed
            }
            DomEventKind::Wheel { delta_x, delta_y } if self.has_horizontal_scroll() => {
                let sideways = if event.modifiers.shift {
                    delta_x + delta_y
                } else {
                    delta_x
                };
                if sideways != 0.0 && self.set_scroll_x(self.scroll_x() - sideways) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Focus => {
                self.shared.borrow_mut().focused = true;
                let (row, col) = (
                    (!self.on_header).then(|| self.shared.borrow().focus),
                    self.focus_col,
                );
                self.focus_at(row, col);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.shared.borrow_mut().focused = false;
                EventResponse::Handled
            }
            // Numpad `*`.
            DomEventKind::KeyDown {
                key_code: vk::NumpadMultiply,
                ..
            } => self.expand_siblings(),
            DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl,
                ..
            } => match KeyCode::from_vk(key_code) {
                Some(key) => self.handle_key(key, shift, ctrl),
                None => EventResponse::Ignored,
            },
            DomEventKind::TextInput(ref text) if text == "*" => self.expand_siblings(),
            DomEventKind::TextInput(ref text) if !self.on_header => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if !c.is_whitespace() && !c.is_control() => self.type_ahead(c),
                    _ => EventResponse::Ignored,
                }
            }
            DomEventKind::Click => self.click(
                event.client_x,
                event.client_y,
                event.modifiers.shift,
                event.modifiers.ctrl,
            ),
            DomEventKind::PointerMove { .. } => {
                let hovered = self.view_row_at(event.client_x, event.client_y);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    self.note_row_state();
                    if let Some(body) = self.body_mut() {
                        body.mark_paint();
                    }
                    return EventResponse::Handled;
                }
                EventResponse::Ignored
            }
            DomEventKind::PointerLeave if self.hovered.is_some() => {
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                if let Some(c) = self.header_ids.iter().position(|id| *id == target) {
                    self.focus_at(None, c);
                    if activate {
                        self.toggle_sort(c);
                    }
                    return EventResponse::Consumed;
                }
                let by_cell = self
                    .cell_ids
                    .iter()
                    .find_map(|((key, col), id)| (*id == target).then_some((*key, Some(*col))));
                let by_row = || {
                    self.row_ids
                        .iter()
                        .find_map(|(key, id)| (*id == target).then_some((*key, None)))
                };
                let Some((key, col)) = by_cell.or_else(by_row) else {
                    return EventResponse::Ignored;
                };
                let index = {
                    let s = self.shared.borrow();
                    let found = s.rows.iter().position(|r| s.provider.key(r.id) == key);
                    found
                };
                let Some(index) = index else {
                    return EventResponse::Ignored;
                };
                let col = col.unwrap_or(self.focus_col);
                self.focus_at(Some(index), col);
                if activate {
                    self.activate(index);
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if target == self.id {
            return self.handle_event(event, rect);
        }
        // The editor holder is the last child while editing: its keys follow
        // the editing rule, everything else goes to the field.
        let in_editor = self.editing.is_some()
            && self.content.last().is_some_and(|h| {
                iron_engine_core::core::widget::find_widget(h.as_ref(), target).is_some()
            });
        if in_editor {
            if matches!(event.kind, DomEventKind::KeyDown { .. }) {
                return self.edit_key(event);
            }
            return match self.content.last_mut() {
                Some(holder) => holder.dispatch_event_to_target(target, event, rect),
                None => EventResponse::Ignored,
            };
        }
        // The paginator is a real child; after it acts, the page
        // follows its counter.
        let in_paginator = self.paginator().is_some()
            && self.content.get(2).is_some_and(|p| {
                iron_engine_core::core::widget::find_widget(p.as_ref(), target).is_some()
            });
        if in_paginator {
            let response = match self.content.get_mut(2) {
                Some(p) => p.dispatch_event_to_target(target, event, rect),
                None => EventResponse::Ignored,
            };
            self.sync_paginator();
            return response;
        }
        if self.h_drag.is_some() {
            if let Some(response) = self.h_thumb_pointer(event) {
                return response;
            }
        }
        if let DomEventKind::Wheel { delta_x, .. } = event.kind {
            // Sideways wheel scrolls the columns.
            if (delta_x != 0.0 || event.modifiers.shift) && self.max_scroll_x() > 0.0 {
                let r = self.handle_event(event, rect);
                if r != EventResponse::Ignored {
                    return r;
                }
            }
            return match self.content.get_mut(1) {
                Some(list) => list.dispatch_event_to_target(target, event, rect),
                None => EventResponse::Ignored,
            };
        }
        // The pointer events of the rows are the grid's, and so is the
        // question of the drag session, which is asked of whatever part of
        // the grid lies under the pointer.
        let pointer = matches!(
            event.kind,
            DomEventKind::Click
                | DomEventKind::PointerMove { .. }
                | DomEventKind::PointerLeave
                | DomEventKind::PointerDown { .. }
                | DomEventKind::PointerUp { .. }
                | DomEventKind::DragOver
        );
        let inside = self
            .content
            .iter()
            .take(2)
            .any(|c| iron_engine_core::core::widget::find_widget(c.as_ref(), target).is_some());
        if pointer && inside {
            return self.handle_event(event, rect);
        }
        EventResponse::Ignored
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let s = self.shared.borrow();
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::TreeGrid, rect)
            .with_label(&self.label)
            .with_focusable(true)
            .with_focused(s.focused)
            .with_multiselectable(s.selection == TreeSelection::Multi)
            .with_busy(!s.pending.is_empty());
        if let (true, Some(edit)) = (s.focused, self.editing.as_ref()) {
            node.active_descendant = Some(edit.field);
        } else if s.focused {
            node.active_descendant = if self.on_header {
                self.header_ids.get(self.focus_col).copied()
            } else {
                s.rows.get(s.focus).and_then(|r| {
                    let key = s.provider.key(r.id);
                    if self.row_nav {
                        self.row_ids.get(&key).copied()
                    } else {
                        self.cell_ids.get(&(key, self.focus_col)).copied()
                    }
                })
            };
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, _rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes = Vec::new();
        {
            let cols = self.cols.borrow();
            for (c, column) in cols.columns.iter().enumerate() {
                let Some(id) = self.header_ids.get(c) else {
                    continue;
                };
                let rect = self.cell_rect(None, c).unwrap_or(self.header_rect);
                let mut node = AccessibleNode::new(*id, AccessibilityRole::ColumnHeader, rect)
                    .with_cell(1, c)
                    .with_label(&column.title);
                if let Some(d) = self.sort_of(c) {
                    node = node.with_sort(match d {
                        SortDirection::Ascending => AccessibleSort::Ascending,
                        SortDirection::Descending => AccessibleSort::Descending,
                    });
                }
                nodes.push(node);
            }
        }
        let Some(list) = self.body() else {
            return nodes;
        };
        let _ = list;
        let window = self.mounted_rows();
        for i in window.clone() {
            self.row_nodes(i, &mut nodes);
        }
        let focus = self.shared.borrow().focus;
        if !window.contains(&focus) {
            self.row_nodes(focus, &mut nodes);
        }
        nodes
    }
}
