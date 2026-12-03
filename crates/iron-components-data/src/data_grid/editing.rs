//! Cell editing, undo and redo.

use super::*;

impl Md3DataGrid {
    /// Called with each written batch (edit, paste, cut,
    /// fill, undo and redo).
    pub fn with_on_cell_edit(mut self, callback: impl Fn(&[CellEdit]) + 'static) -> Self {
        self.on_cell_edit = Some(Rc::new(callback));
        self
    }

    /// Cell value (provider row, column id).
    pub fn cell_value(&self, row: usize, column: &str) -> CellValue {
        self.data.borrow().provider.cell(row, column)
    }

    /// Reads the edit text of a cell of column `column` (like paste
    /// and CSV import): through the column's editor or, without an editor,
    /// through the value type of the first row.
    pub fn parse_value(&self, column: &str, text: &str) -> Result<CellValue, String> {
        let dc = self
            .dc_of(column)
            .ok_or_else(|| fill(self.strings.grid_unknown_column_template, &[column]))?;
        let data = self.data.borrow();
        let editor = match self.columns.get(dc).and_then(|c| c.editor.clone()) {
            Some(e) => e,
            None => {
                let sample = (0..data.provider.len().min(64))
                    .map(|r| data.provider.cell(r, column))
                    .find(|v| *v != CellValue::Empty)
                    .unwrap_or_default();
                editor_for_value(&sample)
            }
        };
        parse_cell_text(&editor, text, data.locale, &data.calendar)
    }

    /// Whether a cell editor is open.
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Validation message that rejected the editor's last value.
    pub fn edit_error(&self) -> Option<&str> {
        self.editing.as_ref()?.error.as_deref()
    }

    /// Whether there is an edit to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is an edit to redo.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Duration of the last paste, in microseconds.
    pub fn last_paste_micros(&self) -> u64 {
        self.last_paste_micros
    }

    /// Selected range: page rows (from 0) and grid columns;
    /// `None` without a range.
    pub fn selection_range(&self) -> Option<(Range<usize>, Range<usize>)> {
        self.anchor?;
        let (rows, cols) = self.range_cells();
        Some((rows.start - 1..rows.end - 1, cols))
    }

    /// View rows (from 1) and grid columns of the range, or only the
    /// focused cell.
    pub(super) fn range_cells(&self) -> (Range<usize>, Range<usize>) {
        let (r, c) = (self.focus_row.max(1), self.focus_col);
        let (ar, ac) = self.anchor.unwrap_or((r, c));
        (ar.min(r)..ar.max(r) + 1, ac.min(c)..ac.max(c) + 1)
    }

    pub(super) fn is_editable_col(&self, dc: usize) -> bool {
        self.data.borrow().provider.is_editable()
            && self.columns.get(dc).is_some_and(|c| c.editor.is_some())
    }

    pub(super) fn locale_pair(&self) -> (Locale, CalendarLocale) {
        let data = self.data.borrow();
        (data.locale, data.calendar.clone())
    }

    /// Opens the editor on the focused cell (Enter or F2). A checkbox
    /// column toggles the value without an editor. `false` if the cell is not editable.
    pub fn begin_edit(&mut self) -> bool {
        if self.editing.is_some() {
            return true;
        }
        let r = self.focus_row;
        if r == 0 {
            return false;
        }
        let Some(dc) = self.data_col(self.focus_col) else {
            return false;
        };
        if !self.is_editable_col(dc) {
            return false;
        }
        let Some(row) = self.row_at(r - 1) else {
            return false;
        };
        let Some(column) = self.columns.get(dc).cloned() else {
            return false;
        };
        let Some(editor) = column.editor.clone() else {
            return false;
        };
        if editor == CellEditor::Checkbox {
            self.toggle_bool(row, dc);
            return false;
        }
        let value = self.cell_value(row, &column.id);
        let (locale, calendar) = self.locale_pair();
        let text = cell_edit_text(&value, locale, &calendar);
        let (widget, field): (Box<dyn Widget>, WidgetId) = match &editor {
            CellEditor::Number | CellEditor::Integer => {
                let digits = if editor == CellEditor::Integer { 0 } else { 6 };
                let mut f =
                    Md3NumberField::new(column.title.clone(), value.as_f64().unwrap_or(0.0))
                        .with_format(
                            NumberFormat::for_locale(locale)
                                .with_grouping(None)
                                .with_fraction_digits(0, digits),
                        );
                f.as_cell_editor(&text);
                let id = f.id();
                (Box::new(f), id)
            }
            CellEditor::Select(options) => {
                let mut s = Md3Select::new(column.title.clone(), options.clone());
                let _ = s.set_selected_index(options.iter().position(|o| *o == text));
                let id = s.id;
                (Box::new(s), id)
            }
            _ => {
                let mut f = Md3TextField::new(column.title.clone()).with_value(text);
                f.set_inline(true);
                let id = f.id;
                (Box::new(f), id)
            }
        };
        let cell = self
            .cell_rect(r, self.focus_col)
            .map(|c| self.clip_to_band(self.focus_col, c))
            .unwrap_or_default();
        let g = self.grid_rect;
        let mut holder = FlexContainer::row().with_child_box(widget);
        holder.style.position = iron_engine_core::css::LayoutPosition::Absolute;
        holder.style.inset_left = CssValue::Dp(cell.x - g.x);
        holder.style.inset_top = CssValue::Dp(cell.y - g.y);
        holder.style.width = CssValue::Dp(cell.width.max(48.0));
        holder.style.height = CssValue::Dp(cell.height.max(24.0));
        holder.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        holder.style.padding_left = CssValue::Dp(8.0);
        holder.style.padding_right = CssValue::Dp(8.0);
        self.content.push(Box::new(holder));
        self.data.borrow_mut().editing_cell = Some((row, dc));
        self.invalidate_rows();
        let (key, rows) = {
            let data = self.data.borrow();
            (data.provider.key(row), data.provider.len())
        };
        self.editing = Some(EditSession {
            row,
            dc,
            key,
            rows,
            editor,
            field,
            error: None,
        });
        self.forward_editor(&DomEvent::new(DomEventKind::Focus));
        announce(
            fill(self.strings.grid_editing_template, &[column.title.as_str()]),
            AccessibleLive::Polite,
        );
        true
    }

    pub(super) fn forward_editor(&mut self, event: &DomEvent) -> EventResponse {
        let Some(field) = self.editing.as_ref().map(|s| s.field) else {
            return EventResponse::Ignored;
        };
        let rect = self
            .widget_rects
            .get(&field)
            .copied()
            .unwrap_or(self.grid_rect);
        match self.content.last_mut() {
            Some(holder) => holder.dispatch_event_to_target(field, event, rect),
            None => EventResponse::Ignored,
        }
    }

    /// Moves the open editor to the cell after a scroll. If the
    /// cell left the view, commits (or discards an invalid value).
    pub(super) fn follow_editor(&mut self) {
        if self.editing.is_none() {
            return;
        }
        let Some(cell) = self
            .cell_rect(self.focus_row, self.focus_col)
            .map(|c| self.clip_to_band(self.focus_col, c))
            .filter(|c| c.width > 0.0 && c.height > 0.0)
        else {
            if !self.commit_edit() {
                self.cancel_edit();
            }
            return;
        };
        let g = self.grid_rect;
        if let Some(holder) = self
            .content
            .last_mut()
            .and_then(|h| h.as_any_mut().downcast_mut::<FlexContainer>())
        {
            holder.style.inset_left = CssValue::Dp(cell.x - g.x);
            holder.style.inset_top = CssValue::Dp(cell.y - g.y);
            holder.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    pub(super) fn editor_widget(&self) -> Option<&dyn Widget> {
        self.editing.as_ref()?;
        Some(self.content.last()?.children().first()?.as_ref())
    }

    pub(super) fn editor_text(&self) -> String {
        let Some(w) = self.editor_widget() else {
            return String::new();
        };
        if let Some(f) = w.as_any().downcast_ref::<Md3TextField>() {
            return f.value().to_owned();
        }
        if let Some(f) = w.as_any().downcast_ref::<Md3NumberField>() {
            return f.text().to_string();
        }
        if let Some(s) = w.as_any().downcast_ref::<Md3Select>() {
            return s.selected_text().unwrap_or_default().to_string();
        }
        String::new()
    }

    pub(super) fn select_open(&self) -> bool {
        self.editor_widget()
            .and_then(|w| w.as_any().downcast_ref::<Md3Select>())
            .is_some_and(|s| s.is_open())
    }

    /// Reads, validates and writes the editor's value. `false` (and the editor stays
    /// open, with the error marked and announced) if the value is rejected.
    pub fn commit_edit(&mut self) -> bool {
        let Some(session) = self.editing.clone() else {
            return true;
        };
        let Some(column) = self.columns.get(session.dc).cloned() else {
            self.end_edit();
            return true;
        };
        let text = self.editor_text();
        let (locale, calendar) = self.locale_pair();
        let parsed = parse_cell_text(&session.editor, &text, locale, &calendar)
            .and_then(|v| column.validate(&v).map(|_| v));
        match parsed {
            Err(message) => {
                if let Some(s) = self.editing.as_mut() {
                    s.error = Some(message.clone());
                }
                if let Some(f) = self
                    .content
                    .last_mut()
                    .and_then(|h| h.children_mut().first_mut())
                    .and_then(|w| w.as_any_mut().downcast_mut::<Md3TextField>())
                {
                    f.set_error_text(Some(message.clone()));
                }
                announce(
                    fill(
                        self.strings.grid_error_in_column_template,
                        &[column.title.as_str(), message.as_str()],
                    ),
                    AccessibleLive::Assertive,
                );
                false
            }
            Ok(value) => {
                self.end_edit();
                // The row is found by its key again; if the owner
                // changed the rows without telling the grid and the row is
                // gone, nothing is written (never another row).
                let row = resolve_row(
                    self.data.borrow().provider.as_ref(),
                    session.key,
                    session.row,
                );
                let Some(row) = row else {
                    announce(self.strings.grid_edit_cancelled, AccessibleLive::Polite);
                    return true;
                };
                let old = self.cell_value(row, &column.id);
                if old != value {
                    let written = self.apply_batch(vec![CellEdit {
                        row,
                        column: column.id.clone(),
                        old,
                        new: value,
                    }]);
                    if written {
                        announce(
                            fill(
                                self.strings.grid_value_changed_template,
                                &[column.title.as_str()],
                            ),
                            AccessibleLive::Polite,
                        );
                    }
                }
                true
            }
        }
    }

    /// After the provider's rows changed (`refresh`), the open edit
    /// follows its row by key. If the row is gone the edit is cancelled: it
    /// never writes into another row. A provider without ids has only
    /// positions: the edit stays only while the row count is the same and
    /// the row at that position still has the key.
    pub(super) fn follow_edit_row(&mut self) {
        let Some((key, row, rows, dc)) =
            self.editing.as_ref().map(|s| (s.key, s.row, s.rows, s.dc))
        else {
            return;
        };
        let (found, len, same_key) = {
            let data = self.data.borrow();
            (
                data.provider.row_of_key(key),
                data.provider.len(),
                row < data.provider.len() && data.provider.key(row) == key,
            )
        };
        let now = found.or_else(|| (len == rows && same_key).then_some(row));
        match now {
            Some(now) => {
                if let Some(session) = self.editing.as_mut() {
                    session.row = now;
                    session.rows = len;
                }
                self.data.borrow_mut().editing_cell = Some((now, dc));
            }
            None => self.cancel_edit(),
        }
    }

    /// Closes the editor without writing.
    pub fn cancel_edit(&mut self) {
        if self.editing.is_some() {
            self.end_edit();
            announce(self.strings.grid_edit_cancelled, AccessibleLive::Polite);
        }
    }

    pub(super) fn end_edit(&mut self) {
        if self.editing.is_none() {
            return;
        }
        self.forward_editor(&DomEvent::new(DomEventKind::Blur));
        self.content.pop();
        self.editing = None;
        self.data.borrow_mut().editing_cell = None;
        self.invalidate_rows();
    }

    /// Writes the new values of a batch and stores what was written in the
    /// history, each edit with the key of its row. `false` when nothing was
    /// written (every edit was refused; the error went to `on_error`).
    pub(super) fn apply_batch(&mut self, edits: Vec<CellEdit>) -> bool {
        if edits.is_empty() {
            return false;
        }
        // The keys are read before writing, while the rows are where the
        // caller saw them.
        let batch: Vec<(u64, CellEdit)> = {
            let data = self.data.borrow();
            edits
                .into_iter()
                .map(|e| (data.provider.key(e.row), e))
                .collect()
        };
        let applied = self.write_keyed(&batch, false);
        if applied.is_empty() {
            return false;
        }
        self.notify_edits(&applied);
        // Only what was written is history: an undo must not "restore" a
        // value that never changed.
        self.history.push(applied);
        true
    }

    /// Calls `on_cell_edit` with the edits that were written.
    fn notify_edits(&self, applied: &[(u64, CellEdit)]) {
        if applied.is_empty() {
            return;
        }
        if let Some(cb) = self.on_cell_edit.clone() {
            let edits: Vec<CellEdit> = applied.iter().map(|(_, e)| e.clone()).collect();
            cb(&edits);
        }
    }

    /// Writes a batch (forward or, with `undo`, reversed and in reverse
    /// order). Each edit finds its row by key, so a history that outlived
    /// inserts and removals writes the right row; an edit whose row is gone,
    /// or that the provider refuses, is skipped and reported once through
    /// `on_error` ([`GridError::Write`]); the cell keeps the value it had.
    /// Returns the edits that were written, in the direction written, with
    /// the rows they were written to.
    pub(super) fn write_keyed(
        &mut self,
        batch: &[(u64, CellEdit)],
        undo: bool,
    ) -> Vec<(u64, CellEdit)> {
        // Values change: the cached matches are stale.
        self.filter_cache = None;
        let mut applied = Vec::with_capacity(batch.len());
        let mut failure: Option<String> = None;
        let missing = self.strings.grid_row_missing;
        {
            let mut data = self.data.borrow_mut();
            let mut write = |(key, e): &(u64, CellEdit)| {
                let Some(row) = resolve_row(data.provider.as_ref(), *key, e.row) else {
                    failure.get_or_insert_with(|| missing.to_string());
                    return;
                };
                let (from, to) = if undo {
                    (e.new.clone(), e.old.clone())
                } else {
                    (e.old.clone(), e.new.clone())
                };
                match data.provider.set_cell(row, &e.column, to.clone()) {
                    Ok(()) => applied.push((
                        *key,
                        CellEdit {
                            row,
                            column: e.column.clone(),
                            old: from,
                            new: to,
                        },
                    )),
                    Err(message) => {
                        failure.get_or_insert(message);
                    }
                }
            };
            if undo {
                batch.iter().rev().for_each(&mut write);
            } else {
                batch.iter().for_each(&mut write);
            }
        }
        if let Some(message) = failure {
            let message = super::provider::localize_provider_error(&message, self.ui_locale);
            self.report_error(GridError::Write(message));
        }
        let reorder = self.touches_order(&applied);
        self.after_edit(&applied, reorder);
        applied
    }

    /// Whether an edit changed a column the view is sorted or filtered by.
    fn touches_order(&self, edits: &[(u64, CellEdit)]) -> bool {
        let ordered = !self.sort.is_empty() || self.filters.iter().any(Option::is_some);
        ordered
            && edits.iter().any(|(_, e)| {
                self.dc_of(&e.column).is_some_and(|dc| {
                    self.sort.iter().any(|(c, _)| *c == dc)
                        || self.filters.get(dc).is_some_and(Option::is_some)
                })
            })
    }

    /// After writing: remounts the rows and rebuilds groups and totals.
    /// When an edited column orders or filters the view (`reorder`), the
    /// edited rows are placed again, the way a reactive provider's `Update`
    /// patch does it (one rule for both paths); the focus stays on its
    /// row by key.
    pub(super) fn after_edit(&mut self, edits: &[(u64, CellEdit)], reorder: bool) {
        if reorder {
            use iron_engine_core::core::graph::ListPatch;
            let patches: Vec<ListPatch> = {
                let data = self.data.borrow();
                let mut rows: Vec<usize> = edits.iter().map(|(_, e)| e.row).collect();
                rows.sort_unstable();
                rows.dedup();
                rows.into_iter()
                    .map(|index| ListPatch::Update {
                        index,
                        key: data.provider.key(index),
                    })
                    .collect()
            };
            if self.patch_order(&patches).is_some() {
                self.update_page();
                if let Some((row, key)) = self.focus_key {
                    if self.focus_row == row {
                        if let Some(now) = self.view_row_of_key(key) {
                            self.focus_row = now;
                        }
                    }
                }
                self.focus_row = self.focus_row.min(self.page_range().len());
                self.remember_focus_key();
                self.compute_footer();
                self.refresh_footer();
                self.invalidate_rows();
                return;
            }
        }
        if self.group_by.is_empty() {
            self.compute_footer();
            self.refresh_footer();
        } else {
            self.apply_grouping();
            self.update_page();
        }
        self.invalidate_rows();
    }

    /// Undoes the last batch. `false` without history.
    pub fn undo(&mut self) -> bool {
        let Some(batch) = self.history.take_undo() else {
            return false;
        };
        let applied = self.write_keyed(&batch, true);
        self.notify_edits(&applied);
        announce(
            fill(
                self.strings.grid_undo_template,
                &[batch.len().to_string().as_str()],
            ),
            AccessibleLive::Polite,
        );
        true
    }

    /// Redoes the last undone batch.
    pub fn redo(&mut self) -> bool {
        let Some(batch) = self.history.take_redo() else {
            return false;
        };
        let applied = self.write_keyed(&batch, false);
        self.notify_edits(&applied);
        announce(
            fill(
                self.strings.grid_redo_template,
                &[batch.len().to_string().as_str()],
            ),
            AccessibleLive::Polite,
        );
        true
    }

    pub(super) fn toggle_bool(&mut self, row: usize, dc: usize) {
        let Some(column) = self.columns.get(dc).cloned() else {
            return;
        };
        let old = self.cell_value(row, &column.id);
        let new = CellValue::Bool(!matches!(old, CellValue::Bool(true)));
        if column.validate(&new).is_err() {
            return;
        }
        // The grid's own words for the value (as the cell paints it),
        // in the layout language.
        let text = if new == CellValue::Bool(true) {
            self.strings.grid_bool_yes
        } else {
            self.strings.grid_bool_no
        };
        if !self.apply_batch(vec![CellEdit {
            row,
            column: column.id.clone(),
            old,
            new,
        }]) {
            return;
        }
        announce(
            fill(
                self.strings.grid_cell_announce_template,
                &[column.title.as_str(), text],
            ),
            AccessibleLive::Polite,
        );
    }

    /// Next editable cell (Tab) or previous one (Shift+Tab) on the page.
    pub(super) fn next_editable(&self, back: bool) -> Option<(usize, usize)> {
        let rows = self.page_range().len();
        let cols = self.total_cols();
        if cols == 0 {
            return None;
        }
        let total = rows * cols;
        let start = (self.focus_row.max(1) - 1) * cols + self.focus_col;
        (1..total).find_map(|step| {
            let i = if back {
                (start + total - step) % total
            } else {
                (start + step) % total
            };
            let (r, c) = (i / cols, i % cols);
            let dc = self.data_col(c)?;
            let editor = self.columns.get(dc)?.editor.as_ref()?;
            (self.is_editable_col(dc) && *editor != CellEditor::Checkbox).then_some((r + 1, c))
        })
    }

    /// Keyboard with the editor open.
    pub(super) fn edit_key(&mut self, event: &DomEvent) -> EventResponse {
        let shift = matches!(event.kind, DomEventKind::KeyDown { shift: true, .. });
        match KeyCode::from_event(event) {
            Some(KeyCode::Escape) => {
                if self.select_open() {
                    return self.forward_editor(event);
                }
                self.cancel_edit();
                EventResponse::Consumed
            }
            Some(KeyCode::Enter) => {
                if self.select_open() {
                    return self.forward_editor(event);
                }
                self.commit_edit();
                EventResponse::Consumed
            }
            Some(KeyCode::Tab) => {
                if self.commit_edit() {
                    if let Some((r, c)) = self.next_editable(shift) {
                        self.anchor = None;
                        self.focus_cell_at(r, c);
                        self.begin_edit();
                    }
                }
                EventResponse::Consumed
            }
            _ => {
                let r = self.forward_editor(event);
                if r == EventResponse::Ignored {
                    EventResponse::Consumed
                } else {
                    r
                }
            }
        }
    }
}

/// The provider row of the edit that was made on the row with key `key`
/// (`hint`: the row it was written to). A provider with ids finds it
/// wherever it is now; one without ids has only positions, and the stored
/// row is trusted as long as it still carries that key.
fn resolve_row(provider: &dyn RowProvider, key: u64, hint: usize) -> Option<usize> {
    provider
        .row_of_key(key)
        .or_else(|| (hint < provider.len() && provider.key(hint) == key).then_some(hint))
}

/// Undo and redo history in batches, every edit with the key of the row
/// it was made on (a position changes when rows come and go; the key does
/// not). A new batch clears redo; past the limit the oldest batch leaves.
///
/// The batches live in an [`EditHistory`] (limit, undo and redo order); the
/// keys ride beside it, one list per batch, and move together with it. The
/// two are only touched here, so they cannot drift apart.
#[derive(Debug, Clone, Default)]
pub(super) struct KeyedHistory {
    edits: EditHistory,
    undo_keys: Vec<Vec<u64>>,
    redo_keys: Vec<Vec<u64>>,
}

impl KeyedHistory {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            edits: EditHistory::new(limit),
            ..Self::default()
        }
    }
    pub(super) fn push(&mut self, batch: Vec<(u64, CellEdit)>) {
        if batch.is_empty() {
            return;
        }
        let (keys, edits): (Vec<u64>, Vec<CellEdit>) = batch.into_iter().unzip();
        self.edits.push(edits);
        self.redo_keys.clear();
        self.undo_keys.push(keys);
        if self.undo_keys.len() > self.edits.len() {
            self.undo_keys.remove(0);
        }
    }
    pub(super) fn can_undo(&self) -> bool {
        self.edits.can_undo()
    }
    pub(super) fn can_redo(&self) -> bool {
        self.edits.can_redo()
    }
    pub(super) fn take_undo(&mut self) -> Option<Vec<(u64, CellEdit)>> {
        let edits = self.edits.take_undo()?;
        let keys = self.undo_keys.pop()?;
        self.redo_keys.push(keys.clone());
        Some(keys.into_iter().zip(edits).collect())
    }
    pub(super) fn take_redo(&mut self) -> Option<Vec<(u64, CellEdit)>> {
        let edits = self.edits.take_redo()?;
        let keys = self.redo_keys.pop()?;
        self.undo_keys.push(keys.clone());
        Some(keys.into_iter().zip(edits).collect())
    }
}
