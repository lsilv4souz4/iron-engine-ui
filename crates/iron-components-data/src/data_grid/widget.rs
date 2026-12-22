//! `impl Widget for Md3DataGrid`.

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

/// The cells of the selected range keep a 12 % `primary` tint: it marks a
/// selection, not an interaction state, so it is not one of the theme's
/// state-layer opacities and stays with the state layer turned off.
const RANGE_CELL_OPACITY: f32 = 0.12;

impl Widget for Md3DataGrid {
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
    /// The grid's own `tick` only moves the sort arrows and drains the
    /// commands its header/filter children queue; both are checked here.
    fn tick_idle(&self) -> bool {
        self.commands.borrow().is_empty()
            && self.paste_wait.is_none()
            && !self.has_export_outcomes()
            && !self.editor_follow
            && !self.arrows.iter().any(ExpressiveSpring::is_active)
            && self.retained.idle(&self.content)
    }
    /// Header, focus, selection and drag visuals change without marks: paint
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
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.export_wake = Some(wakeup.clone());
        iron_engine_core::core::prop::Bind::wake(self.list_changes.as_ref(), &wakeup);
        iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wakeup);
        for child in self.children_mut() {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        for arrow in &mut self.arrows {
            arrow.set_motion(&ctx.motion);
        }
        self.sync_list_changes();
        if self.footer_widget_stale {
            self.refresh_footer();
        }
        self.ui_locale = ctx.locale;
        let strings = ctx.strings();
        let strings_changed = !std::ptr::eq(self.strings, strings);
        if strings_changed {
            self.strings = strings;
            let mut data = self.data.borrow_mut();
            data.strings = strings;
            data.relabel_groups(&self.group_by);
        }
        // Responsive cards: the window size class picks the view. It
        // also sets the touch floor of the row height, so it comes first.
        let compact = ctx.size_class() == iron_engine_core::css::WindowSizeClass::Compact;
        let touch_changed = compact != self.compact;
        if touch_changed {
            self.compact = compact;
            if self.responsive_cards && self.wants_cards() != self.built_cards {
                self.rebuild_keep_page();
            }
        }
        let metrics_changed = ctx.ui_metrics != self.metrics || touch_changed;
        if metrics_changed {
            self.metrics = ctx.ui_metrics;
            {
                // Drawing sizes of the theme, read by the row and card builders.
                let mut data = self.data.borrow_mut();
                data.grid_m = self.metrics.components().data_grid;
                data.card_m = self.metrics.components().grid_card;
            }
            self.apply_row_height();
            self.header_height = self.metrics.row_height(56.0, 20.0, 18.0);
        }
        if metrics_changed || strings_changed {
            let page = self.paginator().map(Md3Paginator::pagination);
            let focus = (self.focus_row, self.focus_col);
            self.rebuild();
            if let (Some(old), Some(p)) = (page, self.paginator_mut()) {
                p.set_page_size(old.page_size());
                p.set_page(old.page());
            }
            self.update_page();
            self.after_data_change();
            self.focus_row = focus.0.min(self.page_range().len());
            self.focus_col = focus.1.min(self.total_cols().saturating_sub(1));
        }
        let (slot, local) = self.item_slot();
        let local = *local;
        if self.items_fade.sync(slot, &local, ctx) {
            self.retained.mark(Dirty::PAINT);
        }
        let mut style = self.style.clone();
        style.min_height = CssValue::Dp(0.0);
        // The grid computes its column rectangles left to right
        // (`compute_col_rects`) for hit tests, focus, editing and
        // accessibility, so its rows must not be mirrored by the engine.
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
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut changed = false;
        for child in &mut self.content {
            changed |= child.prepare_layout(boxes);
        }
        let width = boxes.get(&self.id).map_or(0.0, |r| r.width);
        if self.built_cards {
            if (width - self.viewport_w).abs() > 0.5 {
                self.viewport_w = width;
                self.resolve_columns();
                // The width only changes columns and card width (the card
                // height depends on the columns shown, not on the width).
                if self.update_card_spec() {
                    self.invalidate_rows();
                    let focus = self.card_focus;
                    self.focus_card_at(focus);
                    self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
                    changed = true;
                }
            }
            return changed;
        }
        if (width - self.viewport_w).abs() > 0.5 {
            self.viewport_w = width;
            self.relayout_widths();
            changed = true;
        }
        // The header box of this pass gives the middle band width;
        // a different column window remounts and asks for another pass.
        if let Some(r) = self
            .content
            .get(self.lead())
            .and_then(|h| boxes.get(&h.id()))
        {
            if (r.width - self.header_rect.width).abs() > 0.5 {
                self.header_rect = *r;
                self.compute_col_rects();
                self.clamp_scroll();
                if self.sync_window(true) {
                    self.remount_columns();
                    changed = true;
                }
            }
        }
        changed
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }
    /// Cells, rows and headers are virtual nodes of the grid; the column
    /// menus, the filter popover, the quick filter fields and the paginator
    /// stay real children.
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        let mut out = Vec::new();
        self.visit_semantic_children(&mut |w| {
            out.push(w);
            std::ops::ControlFlow::Continue(())
        });
        out
    }
    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        let bi = self.body_index();
        for (i, child) in self.content.iter().enumerate() {
            if i == bi {
                // The empty placeholder (text or Md3EmptyState with
                // its actions) is real content; rows stay virtual nodes.
                if self.body_state == BodyState::Empty && visit(child.as_ref()).is_break() {
                    return;
                }
                continue;
            }
            if Some(i) == self.paginator_index() {
                if visit(child.as_ref()).is_break() {
                    return;
                }
                continue;
            }
            if Self::visit_interactive(child.as_ref(), visit).is_break() {
                return;
            }
        }
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        for a in &mut self.arrows {
            a.set_reduced_motion(reduced);
        }
        self.items_fade.set_reduced_motion(reduced);
        for child in &mut self.content {
            child.set_reduced_motion(reduced);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self
            .label_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.label = label;
        }
        let mut active = self.drain_export_outcomes();
        for a in &mut self.arrows {
            active |= a.tick(dt);
        }
        for child in &mut self.content {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        if !self.commands.borrow().is_empty() {
            self.drain_commands();
            active = true;
        }
        active |= self.tick_paste(dt);
        if std::mem::take(&mut self.editor_follow) {
            self.follow_editor();
            active = true;
        }
        let hot = if self.items_fade.is_styled() {
            self.hot_item()
        } else {
            None
        };
        if self.items_fade.tick(|| hot, dt) {
            self.retained.mark(Dirty::PAINT);
            active = true;
        }
        active
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        if matches!(
            self.drag,
            Some(
                HeaderDrag::Resize { .. }
                    | HeaderDrag::Reorder { .. }
                    | HeaderDrag::Scroll { .. }
                    | HeaderDrag::RowMove { .. }
            )
        ) || self.selecting
        {
            return Some(self.id);
        }
        self.content.iter().find_map(|c| c.active_capture_widget())
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        for child in &mut self.content {
            child.update_layout_boxes(boxes);
        }
        if self.built_cards {
            self.header_rect = LayoutRect::default();
        } else if let Some(header) = self.content.get(self.lead()) {
            self.header_rect = boxes.get(&header.id()).copied().unwrap_or_default();
        }
        self.grid_rect = boxes.get(&self.id).copied().unwrap_or_default();
        self.footer_rect = self
            .footer_index()
            .and_then(|i| self.content.get(i))
            .and_then(|f| boxes.get(&f.id()).copied())
            .unwrap_or_default();
        let field = self.editing.as_ref().map(|s| s.field);
        self.widget_rects = self
            .menu_ids
            .iter()
            .map(|(_, id)| *id)
            .chain(field)
            .filter_map(|id| Some((id, *boxes.get(&id)?)))
            .collect();
        self.compute_col_rects();
        self.clamp_scroll();
        self.compute_col_rects();
        if self.built_cards {
            self.ensure_card_ids();
        } else {
            self.ensure_focus_ids();
        }
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let row_hover = theme.state_layers().hover;
        let _ = rect;
        if self.built_cards {
            self.render_cards(clip, theme, out);
            return;
        }
        // Header surface and its divider.
        let h = self.header_rect;
        out.push(GpuPrimitiveInstance {
            bounds: h.to_array(),
            clip_bounds: clip.intersect(h).to_array(),
            // style-variant: grid part (header, footer, divider or group row), not a surface
            bg_color: s.surface_container_low.to_linear_f32_rgba(),
            ..Default::default()
        });
        let divider = |r: LayoutRect| LayoutRect::new(r.x, r.y + r.height - 1.0, r.width, 1.0);
        let line = divider(h);
        out.push(GpuPrimitiveInstance {
            bounds: line.to_array(),
            clip_bounds: clip.intersect(line).to_array(),
            // style-variant: grid part (header, footer, divider or group row), not a surface
            bg_color: s.outline_variant.to_linear_f32_rgba(),
            ..Default::default()
        });
        if self.checkbox() {
            if let Some(cell) = self.col_rects.first() {
                let cell = LayoutRect::new(cell.x, h.y, cell.width, h.height);
                self.draw_checkbox(cell, clip, self.select_all_state(), theme, out);
            }
        }
        // Sticky footer with the totals.
        if self.has_footer() {
            let f = self.footer_rect;
            out.push(GpuPrimitiveInstance {
                bounds: f.to_array(),
                clip_bounds: clip.intersect(f).to_array(),
                // style-variant: grid part (header, footer, divider or group row), not a surface
                bg_color: s.surface_container_low.to_linear_f32_rgba(),
                ..Default::default()
            });
            let top = LayoutRect::new(f.x, f.y, f.width, 1.0);
            out.push(GpuPrimitiveInstance {
                bounds: top.to_array(),
                clip_bounds: clip.intersect(top).to_array(),
                // style-variant: grid part (header, footer, divider or group row), not a surface
                bg_color: s.outline_variant.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        let Some(list) = self.body() else {
            return;
        };
        if self.body_state != BodyState::Rows {
            return;
        }
        let view = list.viewport().intersect(clip);
        for i in list.mounted_range() {
            let row = list.item_rect(i);
            if row.intersect(view).is_empty() {
                continue;
            }
            let selected = self.is_row_selected(i);
            let hovered = self.hovered == Some(i);
            if self.data.borrow().group_at(i).is_some() {
                out.push(GpuPrimitiveInstance {
                    bounds: row.to_array(),
                    clip_bounds: view.intersect(row).to_array(),
                    // style-variant: grid part (header, footer, divider or group row), not a surface
                    bg_color: s.surface_container.to_linear_f32_rgba(),
                    ..Default::default()
                });
            }
            let mix = self.item_mix(theme, i, row.height);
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
                            s.secondary_container
                        } else {
                            s.secondary_container.with_alpha(0)
                        },
                        layer: (s.on_surface, if hovered { row_hover } else { 0.0 }),
                    },
                ));
            } else if selected || hovered {
                out.push(GpuPrimitiveInstance {
                    bounds: row.to_array(),
                    clip_bounds: view.intersect(row).to_array(),
                    bg_color: if selected {
                        s.secondary_container.to_linear_f32_rgba()
                    } else {
                        [0.0; 4]
                    },
                    state_color: if hovered {
                        state_layer(s.on_surface, row_hover)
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
                // style-variant: grid part (header, footer, divider or group row), not a surface
                bg_color: s.outline_variant.to_linear_f32_rgba(),
                ..Default::default()
            });
            if self.checkbox() {
                if let Some(cell) = self.col_rects.first() {
                    let cell = LayoutRect::new(cell.x, row.y, cell.width, row.height);
                    let state = AccessibleToggled::from(selected);
                    self.draw_checkbox(cell, view, state, theme, out);
                }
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
        if self.built_cards {
            self.render_cards_text(clip, theme, out);
            return;
        }
        let s = theme.scheme();
        let style = self.metrics.type_style(TypeRole::TitleSmall);
        let h = self.header_rect;
        let menu = if self.column_menu {
            self.metrics.components().data_grid.menu
        } else {
            0.0
        };
        let grid_cols = self.data.borrow().grid_cols.clone();
        for (gc, dc) in grid_cols.iter().enumerate() {
            let Some(c) = *dc else {
                continue;
            };
            let (Some(column), Some(cell)) = (self.columns.get(c), self.col_rects.get(gc)) else {
                continue;
            };
            let cell = LayoutRect::new(cell.x, h.y, cell.width, h.height);
            let band = self.clip_to_band(gc, cell);
            let clip = clip.intersect(band);
            if clip.is_empty() {
                continue;
            }
            let sorted = self.sort.iter().position(|(col, _)| *col == c);
            let filtered = self.filters.get(c).is_some_and(Option::is_some);
            let end = self.data.borrow().align(c, self.row_at(0)) == CellAlign::End;
            let title_w = styled_text_width(&column.title, &style);
            let room = (cell.width
                - 2.0 * self.metrics.components().data_grid.cell_padding
                - self.metrics.components().data_grid.arrow
                - 4.0
                - menu)
                .max(0.0);
            let right =
                cell.x + cell.width - self.metrics.components().data_grid.cell_padding - menu;
            let (title_x, arrow_x) = if end {
                let tx = right - title_w.min(room);
                (tx, tx - 4.0 - self.metrics.components().data_grid.arrow)
            } else {
                let tx = cell.x + self.metrics.components().data_grid.cell_padding;
                (tx, tx + title_w.min(room) + 4.0)
            };
            let text_clip = LayoutRect::new(
                cell.x + self.metrics.components().data_grid.cell_padding,
                cell.y,
                (cell.width - 2.0 * self.metrics.components().data_grid.cell_padding - menu)
                    .max(0.0),
                cell.height,
            );
            out.push(styled_label_command(
                &column.title,
                title_x,
                cell,
                &style,
                if sorted.is_some() || filtered {
                    s.on_surface
                } else {
                    s.on_surface_variant
                },
                clip.intersect(text_clip),
            ));
            if filtered {
                let fx = if end {
                    title_x - self.metrics.components().data_grid.filter_icon - 4.0
                } else {
                    (title_x + title_w.min(room) + 4.0)
                        .min(right - self.metrics.components().data_grid.filter_icon)
                };
                out.push(TextDrawCommand::vector_path(
                    FILTER_PATH,
                    fx,
                    cell.y + 4.0,
                    self.metrics.components().data_grid.filter_icon as u32,
                    s.primary.to_linear_f32_rgba(),
                    clip.to_array(),
                ));
            }
            if let (Some(priority), Some(spring)) = (sorted, self.arrows.get(c)) {
                out.push(TextDrawCommand::vector_path(
                    arrow_path(spring.value()),
                    arrow_x,
                    cell.y + (cell.height - self.metrics.components().data_grid.arrow) * 0.5,
                    self.metrics.components().data_grid.arrow as u32,
                    s.on_surface.to_linear_f32_rgba(),
                    clip.intersect(cell).to_array(),
                ));
                if self.sort.len() > 1 {
                    let small = self.metrics.type_style(TypeRole::LabelSmall);
                    let num = LayoutRect::new(
                        cell.x,
                        cell.y + cell.height * 0.25,
                        cell.width,
                        cell.height * 0.5,
                    );
                    out.push(styled_label_command(
                        &(priority + 1).to_string(),
                        arrow_x + self.metrics.components().data_grid.arrow,
                        num,
                        &small,
                        s.on_surface_variant,
                        clip.intersect(cell),
                    ));
                }
            }
        }
        // Check marks over the painted boxes.
        if self.checkbox() {
            let Some(first) = self.col_rects.first().copied() else {
                return;
            };
            let mark = |cell: LayoutRect, view: LayoutRect, out: &mut Vec<TextDrawCommand>| {
                out.push(TextDrawCommand::vector_path(
                    CHECK_PATH,
                    cell.x + (cell.width - self.metrics.components().data_grid.check) * 0.5,
                    cell.y + (cell.height - self.metrics.components().data_grid.check) * 0.5,
                    self.metrics.components().data_grid.check as u32,
                    s.on_primary.to_linear_f32_rgba(),
                    view.to_array(),
                ));
            };
            if self.select_all_state() == AccessibleToggled::True {
                mark(
                    LayoutRect::new(first.x, h.y, first.width, h.height),
                    clip,
                    out,
                );
            }
            if let (Some(list), BodyState::Rows) = (self.body(), self.body_state) {
                let view = list.viewport().intersect(clip);
                for i in list.mounted_range() {
                    if self.is_row_selected(i) {
                        let row = list.item_rect(i);
                        mark(
                            LayoutRect::new(first.x, row.y, first.width, row.height),
                            view,
                            out,
                        );
                    }
                }
            }
        }
    }
    /// The grid orders its own marks above its cells.
    fn is_stacking_context(&self) -> bool {
        true
    }
    /// Band edges, the horizontal bar, drag feedback, the range, the edited
    /// cell and the focus ring cover the cells but stay in the base layer:
    /// a sibling painted later (a panel over the grid) covers them. Only
    /// the validation tooltip floats ([`Widget::render_overlay`]).
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.built_cards {
            self.render_cards_raised(clip, theme, out);
            return;
        }
        let s = theme.scheme();
        let grid = rect.intersect(clip);
        // Pinned band edges.
        for x in self.band_dividers() {
            let line = LayoutRect::new(x - 0.5, rect.y, 1.0, rect.height);
            out.push(GpuPrimitiveInstance {
                bounds: line.to_array(),
                clip_bounds: grid.intersect(line).to_array(),
                // style-variant: grid part (header, footer, divider or group row), not a surface
                bg_color: s.outline_variant.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        // Horizontal scroll bar of the middle band.
        if let Some((_, thumb)) = self.horizontal_bar() {
            out.push(GpuPrimitiveInstance {
                bounds: thumb.to_array(),
                clip_bounds: grid.intersect(thumb).to_array(),
                corner_radii: [2.0; 4], // geometry: data-grid cell mark
                bg_color: s.on_surface_variant.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        // Drag feedback: the edge being resized, the drop position.
        let feedback = match self.drag {
            Some(HeaderDrag::Resize { dc, .. }) => self
                .gc_of(dc)
                .and_then(|gc| self.col_rects.get(gc))
                .map(|r| r.x + r.width),
            Some(HeaderDrag::Reorder { dc, x }) => {
                self.drop_target(dc, x).and_then(|(other, after)| {
                    let r = self.col_rects.get(self.gc_of(other)?)?;
                    Some(if after { r.x + r.width } else { r.x })
                })
            }
            _ => None,
        };
        if let Some(x) = feedback {
            let line = LayoutRect::new(x - 1.0, rect.y, 2.0, rect.height);
            out.push(GpuPrimitiveInstance {
                bounds: line.to_array(),
                clip_bounds: grid.intersect(line).to_array(),
                bg_color: s.primary.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        // Where the dragged row lands.
        if let Some(line) = self.row_move_line() {
            out.push(GpuPrimitiveInstance {
                bounds: line.to_array(),
                clip_bounds: grid.intersect(line).to_array(),
                corner_radii: [1.0; 4], // geometry: data-grid cell mark
                bg_color: s.primary.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        // Range selection.
        if let (Some(list), true) = (self.body(), self.anchor.is_some()) {
            let vp = list.viewport().intersect(clip);
            let (rows, cols) = self.range_cells();
            for view in list.mounted_range() {
                if !rows.contains(&(view + 1)) {
                    continue;
                }
                for col in cols.clone() {
                    let Some(cell) = self.cell_rect(view + 1, col) else {
                        continue;
                    };
                    let cell = self.clip_to_band(col, cell).intersect(vp);
                    if cell.is_empty() {
                        continue;
                    }
                    out.push(GpuPrimitiveInstance {
                        bounds: cell.to_array(),
                        clip_bounds: cell.to_array(),
                        bg_color: state_layer(s.primary, RANGE_CELL_OPACITY),
                        ..Default::default()
                    });
                }
            }
        }
        // The cell being edited, and the validation tooltip.
        if let Some(session) = &self.editing {
            if let Some(cell) = self.cell_rect(self.focus_row, self.focus_col) {
                let color = if session.error.is_some() {
                    s.error
                } else {
                    s.primary
                };
                out.push(GpuPrimitiveInstance {
                    bounds: cell.to_array(),
                    clip_bounds: grid
                        .intersect(self.clip_to_band(self.focus_col, cell))
                        .to_array(),
                    border_color: color.to_linear_f32_rgba(),
                    notch_data: [0.0, 0.0, 2.0, 0.0],
                    ..Default::default()
                });
            }
        }
        // Focus-visible.
        if !self.focused
            || !iron_engine_core::core::interaction::focus_visible()
            || self.body_state != BodyState::Rows && self.focus_row > 0
        {
            return;
        }
        let Some(cell) = self.cell_rect(self.focus_row, self.focus_col) else {
            return;
        };
        let bounds = if self.focus_row == 0 {
            self.header_rect
        } else {
            self.body().map_or(clip, VirtualList::viewport)
        };
        let bounds = self.clip_to_band(self.focus_col, bounds);
        if cell.intersect(bounds).is_empty() {
            return;
        }
        out.push(
            iron_controls::widget_kit::expressive_support::focus_ring_instance(
                cell,
                clip.intersect(bounds),
                md3_design::tokens::CornerRole::ExtraSmall,
                theme,
            ),
        );
    }
    /// The validation tooltip of the edited cell floats above the page.
    fn render_overlay(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.built_cards || self.editing.is_none() {
            return;
        }
        if let Some((tip, _)) = self.error_tip() {
            let look = iron_controls::widget_kit::style::resolve(
                theme,
                md3_design::app_style::StyleSlot::Tooltip,
                &iron_controls::widget_kit::style::StyleOverride::NONE,
                tip.height,
            );
            out.push(iron_controls::widget_kit::style::paint_surface(
                theme, &look, tip, tip, 1.0,
            ));
        }
    }
    fn render_overlay_text(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if let Some((tip, text)) = self.error_tip() {
            let style = self.metrics.type_style(TypeRole::BodySmall);
            out.push(styled_label_command(
                &text,
                tip.x + 8.0,
                tip,
                &style,
                iron_controls::widget_kit::style::resolve(
                    theme,
                    md3_design::app_style::StyleSlot::Tooltip,
                    &iron_controls::widget_kit::style::StyleOverride::NONE,
                    tip.height,
                )
                .on_fill,
                tip,
            ));
        }
    }
    fn ime_caret_area(&self, _rect: LayoutRect) -> Option<LayoutRect> {
        let field = self.editing.as_ref()?.field;
        let rect = self.widget_rects.get(&field).copied()?;
        self.editor_widget()?.ime_caret_area(rect)
    }
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.editor_widget()?.text_input_traits()
    }
    fn handle_event(&mut self, event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        // Focus, keys and clicks move the state the row style follows.
        if !matches!(event.kind, DomEventKind::PointerMove { .. }) {
            self.note_item_state();
        }
        if self.editing.is_some() {
            match event.kind {
                DomEventKind::KeyDown { .. } => return self.edit_key(event),
                DomEventKind::TextInput(_)
                | DomEventKind::ImePreedit(..)
                | DomEventKind::AccessibilitySetValue(_)
                | DomEventKind::AccessibilitySetSelection { .. }
                | DomEventKind::KeyUp { .. } => return self.forward_editor(event),
                DomEventKind::Blur => {
                    if !self.commit_edit() {
                        self.cancel_edit();
                    }
                    self.focused = false;
                    return EventResponse::Handled;
                }
                // The wheel scrolls and the editor follows the cell (before
                // it committed). If the cell leaves the view, it commits as before.
                DomEventKind::Wheel { .. } => self.editor_follow = true,
                _ => {}
            }
        }
        if self.built_cards {
            if let Some(response) = self.card_event(event) {
                return response;
            }
        }
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                let (r, c) = (self.focus_row, self.focus_col);
                self.move_focus(r, c);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl,
                alt,
            } => match KeyCode::from_vk(key_code) {
                Some(key) => self.handle_key(key, shift, ctrl, alt),
                None => EventResponse::Ignored,
            },
            DomEventKind::Click => self.click(
                event.client_x,
                event.client_y,
                event.modifiers.shift,
                event.modifiers.ctrl,
            ),
            DomEventKind::PointerDown { .. } => self.pointer_down(
                event.client_x,
                event.client_y,
                event.modifiers.shift,
                event.modifiers.ctrl,
            ),
            DomEventKind::PointerUp { .. } => self.pointer_up(event.client_x),
            DomEventKind::PointerMove { .. } => {
                if let Some(response) = self.pointer_move(event.client_x, event.client_y) {
                    return response;
                }
                let hovered = self.view_row_at(event.client_x, event.client_y);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    self.note_item_state();
                    return EventResponse::Handled;
                }
                EventResponse::Ignored
            }
            DomEventKind::PointerCancel => {
                if matches!(self.drag, Some(HeaderDrag::RowMove { .. })) {
                    release_unrouted_drag(self.id);
                }
                self.drag = None;
                self.selecting = false;
                EventResponse::Handled
            }
            DomEventKind::DragOver
            | DomEventKind::DragEnter
            | DomEventKind::DragLeave
            | DomEventKind::Drop
            | DomEventKind::DragEnd { .. } => self
                .row_session_event(event)
                .unwrap_or(EventResponse::Ignored),
            DomEventKind::PointerLeave if self.hovered.is_some() => {
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Wheel { delta_x, delta_y } => {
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
            DomEventKind::AccessibilityItem { target, activate } => {
                let n = self.columns.len();
                if let Some(slot) = self.header_ids.iter().position(|id| *id == target) {
                    let gc = if slot == n {
                        self.data
                            .borrow()
                            .grid_cols
                            .iter()
                            .position(Option::is_none)
                    } else {
                        self.gc_of(slot)
                    };
                    let Some(gc) = gc else {
                        return EventResponse::Ignored;
                    };
                    self.focus_cell_at(0, gc);
                    if activate {
                        match self.data_col(gc) {
                            None => self.toggle_page_selection(),
                            Some(dc) => self.toggle_sort(dc, false),
                        }
                    }
                    return EventResponse::Consumed;
                }
                let found = self.id_cells.get(&target).copied();
                let Some((key, slot)) = found else {
                    return EventResponse::Ignored;
                };
                let gc = if slot == usize::MAX {
                    self.data
                        .borrow()
                        .grid_cols
                        .iter()
                        .position(Option::is_none)
                } else {
                    self.gc_of(slot)
                };
                let Some(col) = gc else {
                    return EventResponse::Ignored;
                };
                let view = self
                    .visible_rows()
                    .chain(self.focus_row.checked_sub(1))
                    .find(|v| self.row_key(*v) == Some(key));
                let Some(view) = view else {
                    return EventResponse::Ignored;
                };
                self.focus_cell_at(view + 1, col);
                if activate {
                    self.toggle_row(view);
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
            let response = self.handle_event(event, rect);
            self.drain_commands();
            return response;
        }
        let in_editor = self.editing.is_some()
            && self.content.last().is_some_and(|h| {
                iron_engine_core::core::widget::find_widget(h.as_ref(), target).is_some()
            });
        if in_editor && matches!(event.kind, DomEventKind::KeyDown { .. }) {
            return self.edit_key(event);
        }
        // The drag session asks the widget under the pointer, which is
        // whatever part of the grid lies there (the list of rows, a cell
        // widget). That part answers first, so a drop target inside a
        // cell wins; then the grid is asked for its own row.
        if matches!(event.kind, DomEventKind::DragOver)
            && matches!(self.drag, Some(HeaderDrag::RowMove { .. }))
        {
            let inside = self.content.iter().any(|part| {
                iron_engine_core::core::widget::find_widget(part.as_ref(), target).is_some()
            });
            let inner = self.forward(target, event, rect);
            return match self.row_session_event(event) {
                Some(own) if inside => inner.merge(own),
                _ => inner,
            };
        }
        let in_paginator = self.paginator_index().is_some_and(|i| {
            self.content.get(i).is_some_and(|p| {
                iron_engine_core::core::widget::find_widget(p.as_ref(), target).is_some()
            })
        });
        let pointer = matches!(
            event.kind,
            DomEventKind::Click
                | DomEventKind::PointerMove { .. }
                | DomEventKind::PointerLeave
                | DomEventKind::PointerDown { .. }
                | DomEventKind::PointerUp { .. }
        );
        let in_grid_body = self.body().is_some_and(|b| b.id() == target)
            || self
                .content
                .get(self.lead())
                .is_some_and(|h| h.id() == target);
        if (pointer && in_grid_body) || ((self.drag.is_some() || self.selecting) && pointer) {
            return self.handle_event(event, rect);
        }
        if let DomEventKind::Wheel { .. } = event.kind {
            let sideways = matches!(event.kind, DomEventKind::Wheel { delta_x, .. } if delta_x != 0.0)
                || event.modifiers.shift;
            if sideways && self.max_scroll_x() > 0.0 {
                let r = self.handle_event(event, rect);
                if r != EventResponse::Ignored {
                    return r;
                }
            }
        }
        let response = self.forward(target, event, rect);
        if in_paginator {
            self.sync_paginator();
        }
        self.drain_commands();
        response
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if self.built_cards {
            return Some(self.cards_accessibility_node(rect));
        }
        let description = if self.filters.iter().any(Option::is_some) {
            self.filter_count_text()
        } else {
            self.count_text()
        };
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Grid, rect)
            .with_label(&self.label)
            .with_description(Some(description))
            .with_focusable(true)
            .with_focused(self.focused)
            .with_busy(self.body_state == BodyState::Loading)
            .with_multiselectable(self.mode == ListSelection::Multi);
        if let (true, Some(s)) = (self.focused, self.editing.as_ref()) {
            node.active_descendant = Some(s.field);
        } else if self.focused {
            node.active_descendant = if self.focus_row == 0 {
                self.header_id(self.focus_col)
            } else {
                self.row_key(self.focus_row - 1).and_then(|k| {
                    self.cell_ids
                        .get(&(k, self.col_key(self.focus_col)))
                        .copied()
                })
            };
        }
        Some(node)
    }
    fn virtual_accessibility_nodes(&self, _rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes = Vec::new();
        if self.built_cards {
            self.card_nodes(&mut nodes);
            return nodes;
        }
        for col in 0..self.total_cols() {
            let Some(id) = self.header_id(col) else {
                continue;
            };
            let rect = self
                .cell_rect(0, col)
                .map_or(self.header_rect, |r| self.clip_to_band(col, r));
            let mut node =
                AccessibleNode::new(id, AccessibilityRole::ColumnHeader, rect).with_cell(0, col);
            match self.data_col(col) {
                Some(dc) => {
                    if let Some(column) = self.columns.get(dc) {
                        node = node.with_label(&column.title);
                    }
                    if let Some((_, d)) = self.sort.iter().find(|(c, _)| *c == dc) {
                        node = node.with_sort(match d {
                            SortDirection::Ascending => AccessibleSort::Ascending,
                            SortDirection::Descending => AccessibleSort::Descending,
                        });
                    }
                    if self.filters.get(dc).is_some_and(Option::is_some) {
                        node = node
                            .with_description(Some(self.strings.grid_filtered_description.into()));
                    }
                }
                None => {
                    node = node
                        .with_label(self.strings.grid_select_all_page)
                        .with_toggled(self.select_all_state());
                }
            }
            nodes.push(node);
        }
        if self.has_footer() {
            let total = self.data.borrow().view_len();
            nodes.push(
                AccessibleNode::new(self.footer_id, AccessibilityRole::Row, self.footer_rect)
                    .with_label(fill(
                        self.strings.grid_footer_label_template,
                        &[self.footer_summary().as_str()],
                    ))
                    .with_cell(total + 1, 0),
            );
        }
        if self.body_state != BodyState::Rows {
            return nodes;
        }
        let visible = self.visible_rows();
        for view in visible.clone() {
            self.row_nodes(view, &mut nodes);
        }
        if let Some(focus) = self.focus_row.checked_sub(1) {
            if !visible.contains(&focus) {
                self.row_nodes(focus, &mut nodes);
            }
        }
        nodes
    }
}
