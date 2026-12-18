//! Cell editing of `Md3TreeGrid`: the data grid's editor, keys and
//! validation over a node's cell.

use super::*;
use crate::data_grid_model::CellEditor;

/// A changed cell of the treegrid (node, column, before and after), the
/// treegrid's form of the data grid's `CellEdit` (a node instead of a row).
#[derive(Debug, Clone, PartialEq)]
pub struct TreeCellEdit {
    /// The edited node.
    pub node: NodeId,
    /// Id of the column.
    pub column: String,
    /// Value before the edit.
    pub old: CellValue,
    /// Value after the edit.
    pub new: CellValue,
}

/// The open editor.
#[derive(Debug, Clone)]
pub(super) struct TreeEditSession {
    pub(super) node: NodeId,
    /// Column of the grid.
    pub(super) col: usize,
    pub(super) editor: CellEditor,
    /// Widget that receives the keyboard (the field or the picker).
    pub(super) field: WidgetId,
    pub(super) error: Option<String>,
    /// The cell the holder was last placed over.
    pub(super) placed: LayoutRect,
}

pub(super) type CellEditCallback = Rc<dyn Fn(&[TreeCellEdit])>;

impl Md3TreeGrid {
    /// Called with each written edit (the data grid's `with_on_cell_edit`,
    /// with nodes).
    pub fn with_on_cell_edit(mut self, callback: impl Fn(&[TreeCellEdit]) + 'static) -> Self {
        self.on_cell_edit = Some(Rc::new(callback));
        self
    }

    /// Whether a cell editor is open.
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Validation message that rejected the editor's last value.
    pub fn edit_error(&self) -> Option<&str> {
        self.editing.as_ref()?.error.as_deref()
    }

    /// Whether column `col` of `node` can be edited: a column other than the
    /// tree one, with an editor ([`Column::with_editor`]), an editable
    /// provider ([`TreeProvider::is_editable`]) and an enabled node.
    pub fn is_editable_cell(&self, node: NodeId, col: usize) -> bool {
        let cols = self.cols.borrow();
        let s = self.shared.borrow();
        col != cols.tree
            && cols.columns.get(col).is_some_and(|c| c.editor.is_some())
            && s.provider.is_editable()
            && !s.provider.is_disabled(node)
    }

    /// Opens the editor on the focused cell (Enter or F2, as in the data
    /// grid; cell navigation only). A checkbox column toggles the value
    /// without an editor. `false` if the cell is not editable.
    pub fn begin_edit(&mut self) -> bool {
        if self.editing.is_some() {
            return true;
        }
        if self.on_header || self.row_nav {
            return false;
        }
        let col = self.focus_col;
        let Some(node) = self.focused_node() else {
            return false;
        };
        if !self.is_editable_cell(node, col) {
            return false;
        }
        let Some(column) = self.cols.borrow().columns.get(col).cloned() else {
            return false;
        };
        let Some(editor) = column.editor.clone() else {
            return false;
        };
        if editor == CellEditor::Checkbox {
            self.toggle_bool(node, &column);
            return false;
        }
        let value = self.shared.borrow().provider.cell(node, &column.id);
        let (locale, calendar) = {
            let cols = self.cols.borrow();
            (cols.locale, cols.calendar.clone())
        };
        let (widget, field) =
            crate::grid_common::build_cell_editor(&column, &editor, &value, locale, &calendar);
        let focus = self.shared.borrow().focus;
        let cell = self.cell_rect(Some(focus), col).unwrap_or_default();
        let mut holder = crate::grid_common::editor_holder(widget, cell, self.grid_rect);
        if let Some(wake) = &self.wake {
            holder.set_wakeup_notifier(wake.clone());
        }
        self.content.push(Box::new(holder));
        self.cols.borrow_mut().editing = Some((node, col));
        self.editing = Some(TreeEditSession {
            node,
            col,
            editor,
            field,
            error: None,
            placed: cell,
        });
        self.invalidate_rows();
        self.forward_editor(&DomEvent::new(DomEventKind::Focus));
        announce(
            fill(
                UiStrings::of(locale).grid_editing_template,
                &[column.title.as_str()],
            ),
            AccessibleLive::Polite,
        );
        true
    }

    /// The editor widget, while editing.
    pub(super) fn editor_widget(&self) -> Option<&dyn Widget> {
        self.editing.as_ref()?;
        crate::grid_common::holder_editor(self.content.last()?.as_ref())
    }

    pub(super) fn forward_editor(&mut self, event: &DomEvent) -> EventResponse {
        if self.editing.is_none() {
            return EventResponse::Ignored;
        }
        let Some(field) = self.editing.as_ref().map(|s| s.field) else {
            return EventResponse::Ignored;
        };
        let rect = self.editor_rect.unwrap_or(self.grid_rect);
        match self.content.last_mut() {
            Some(holder) => holder.dispatch_event_to_target(field, event, rect),
            None => EventResponse::Ignored,
        }
    }

    /// Reads, validates and writes the editor's value. `false` (and the
    /// editor stays open, with the error marked and announced) if the value
    /// is rejected.
    pub fn commit_edit(&mut self) -> bool {
        let Some(session) = self.editing.clone() else {
            return true;
        };
        let Some(column) = self.cols.borrow().columns.get(session.col).cloned() else {
            self.end_edit();
            return true;
        };
        let text = self
            .editor_widget()
            .map(crate::grid_common::editor_text)
            .unwrap_or_default();
        let (locale, calendar) = {
            let cols = self.cols.borrow();
            (cols.locale, cols.calendar.clone())
        };
        let strings = UiStrings::of(locale);
        match crate::grid_common::parse_edit(&column, &session.editor, &text, locale, &calendar) {
            Err(message) => {
                if let Some(s) = self.editing.as_mut() {
                    s.error = Some(message.clone());
                }
                if let Some(holder) = self.content.last_mut() {
                    crate::grid_common::show_editor_error(holder.as_mut(), &message);
                }
                announce(
                    fill(
                        strings.grid_error_in_column_template,
                        &[column.title.as_str(), message.as_str()],
                    ),
                    AccessibleLive::Assertive,
                );
                false
            }
            Ok(value) => {
                self.end_edit();
                if self.write_cell(session.node, &column, value) {
                    announce(
                        fill(
                            strings.grid_value_changed_template,
                            &[column.title.as_str()],
                        ),
                        AccessibleLive::Polite,
                    );
                }
                true
            }
        }
    }

    /// Closes the editor without writing.
    pub fn cancel_edit(&mut self) {
        if self.editing.is_some() {
            self.end_edit();
            let locale = self.cols.borrow().locale;
            announce(
                UiStrings::of(locale).grid_edit_cancelled,
                AccessibleLive::Polite,
            );
        }
    }

    /// Commits, or cancels a value the column refuses.
    pub(super) fn finish_edit(&mut self) {
        if self.editing.is_some() && !self.commit_edit() {
            self.cancel_edit();
        }
    }

    pub(super) fn end_edit(&mut self) {
        if self.editing.is_none() {
            return;
        }
        self.forward_editor(&DomEvent::new(DomEventKind::Blur));
        self.content.pop();
        self.editing = None;
        self.editor_rect = None;
        self.cols.borrow_mut().editing = None;
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        self.invalidate_rows();
    }

    /// Drops the editor without a word (its widgets are being rebuilt).
    pub(super) fn drop_edit(&mut self) {
        if self.editing.take().is_some() {
            self.editor_rect = None;
            self.cols.borrow_mut().editing = None;
        }
    }

    /// Writes `value` into the node's cell of `column` (when it changed),
    /// tells `on_cell_edit` and relists what the value orders or filters.
    /// `false` when nothing was written.
    fn write_cell(&mut self, node: NodeId, column: &Column, value: CellValue) -> bool {
        let old = self.shared.borrow().provider.cell(node, &column.id);
        if old == value {
            return false;
        }
        let written = self
            .shared
            .borrow_mut()
            .provider
            .set_cell(node, &column.id, value.clone());
        if let Err(message) = written {
            let locale = self.cols.borrow().locale;
            announce(
                crate::data_grid::localize_provider_error(&message, locale),
                AccessibleLive::Assertive,
            );
            return false;
        }
        if let Some(cb) = self.on_cell_edit.clone() {
            cb(&[TreeCellEdit {
                node,
                column: column.id.clone(),
                old,
                new: value,
            }]);
        }
        // Sorted siblings are cached by their ids: a new value may move them.
        self.shared.borrow_mut().sorted.clear();
        if !self.refilter_if_filtered() {
            if self.sort.is_some() {
                self.after_structure_change();
            } else {
                self.invalidate_rows();
            }
        }
        true
    }

    /// A checkbox column flips its value without an editor.
    fn toggle_bool(&mut self, node: NodeId, column: &Column) {
        let old = self.shared.borrow().provider.cell(node, &column.id);
        let new = CellValue::Bool(!matches!(old, CellValue::Bool(true)));
        if column.validate(&new).is_err() {
            return;
        }
        if self.write_cell(node, column, new.clone()) {
            let strings = UiStrings::of(self.cols.borrow().locale);
            let text = if new == CellValue::Bool(true) {
                strings.grid_bool_yes
            } else {
                strings.grid_bool_no
            };
            announce(
                fill(
                    strings.grid_cell_announce_template,
                    &[column.title.as_str(), text],
                ),
                AccessibleLive::Polite,
            );
        }
    }

    /// Next editable cell (Tab) or previous one (Shift+Tab) over the
    /// visible rows, row by row: (visible row, column).
    pub(super) fn next_editable(&self, back: bool) -> Option<(usize, usize)> {
        let focus = self.shared.borrow().focus;
        self.next_editable_from(focus, self.focus_col, back, false)
    }

    /// The editable cell after (or before, `back`) the cell at visible row
    /// `row`, column `col`; with `inclusive`, that cell itself counts.
    fn next_editable_from(
        &self,
        row: usize,
        col: usize,
        back: bool,
        inclusive: bool,
    ) -> Option<(usize, usize)> {
        let rows = self.visible_len();
        let cols = self.total_cols();
        if rows == 0 || cols == 0 {
            return None;
        }
        let total = rows * cols;
        let start = row.min(rows - 1) * cols + col.min(cols - 1);
        (usize::from(!inclusive)..total).find_map(|step| {
            let i = if back {
                (start + total - step) % total
            } else {
                (start + step) % total
            };
            let (r, c) = (i / cols, i % cols);
            let node = self.visible_node(r)?;
            self.tab_stop(node, c).then_some((r, c))
        })
    }

    /// Whether Tab stops on the cell of `node` in column `c` to edit it (a
    /// checkbox flips with Space and is passed over).
    fn tab_stop(&self, node: NodeId, c: usize) -> bool {
        let checkbox = self
            .cols
            .borrow()
            .columns
            .get(c)
            .is_some_and(|col| col.editor == Some(CellEditor::Checkbox));
        !checkbox && self.is_editable_cell(node, c)
    }

    /// Tab or Shift+Tab with the editor open: commits, then edits the next
    /// cell. The next cell is chosen **by node** before the commit, because
    /// the commit may relist the rows (a filter the new value no longer
    /// passes, a sort it moves): a visible-row index taken before would
    /// point at another node afterwards. If that node left the list, the
    /// first row after (before, `back`) where it was that is still listed
    /// takes the edit.
    fn commit_and_move(&mut self, back: bool) {
        let target = self.next_editable(back).and_then(|(r, c)| {
            let node = self.visible_node(r)?;
            // Only the edited node and its ancestors can leave the list on
            // a commit, so a window one tree deep always reaches a survivor.
            let window: Vec<NodeId> = (1..=crate::tree_view::MAX_TREE_DEPTH + 1)
                .filter_map(|step| {
                    let at = if back { r.checked_sub(step)? } else { r + step };
                    self.visible_node(at)
                })
                .collect();
            Some((node, c, window))
        });
        if !self.commit_edit() {
            return;
        }
        let Some((node, c, window)) = target else {
            return;
        };
        let next = match self.row_of(node) {
            Some(r) => self.next_editable_from(r, c, back, true),
            None => window.iter().find_map(|n| self.row_of(*n)).and_then(|r| {
                let first = if back { self.total_cols() } else { 0 };
                self.next_editable_from(r, first, back, true)
            }),
        };
        if let Some((r, c)) = next {
            self.anchor = None;
            self.focus_at(Some(r), c);
            self.begin_edit();
        }
    }

    /// Keyboard with the editor open: the data grid's keys.
    pub(super) fn edit_key(&mut self, event: &DomEvent) -> EventResponse {
        use crate::grid_common::EditKey;
        let select_open = self
            .editor_widget()
            .is_some_and(crate::grid_common::editor_select_open);
        match crate::grid_common::edit_key(event, select_open) {
            EditKey::Menu => self.forward_editor(event),
            EditKey::Cancel => {
                self.cancel_edit();
                EventResponse::Consumed
            }
            EditKey::Commit => {
                self.commit_edit();
                EventResponse::Consumed
            }
            EditKey::Move { back } => {
                self.commit_and_move(back);
                EventResponse::Consumed
            }
            EditKey::Field => {
                let r = self.forward_editor(event);
                if r == EventResponse::Ignored {
                    EventResponse::Consumed
                } else {
                    r
                }
            }
        }
    }

    /// After a layout: the holder goes over its cell when the cell moved
    /// (a relist, the focus scrolled to it); another layout pass follows.
    pub(super) fn place_editor(&mut self) {
        let Some((node, col, placed)) = self.editing.as_ref().map(|s| (s.node, s.col, s.placed))
        else {
            return;
        };
        let Some(cell) = self
            .row_of(node)
            .and_then(|row| self.cell_rect(Some(row), col))
        else {
            return;
        };
        if cell == placed {
            return;
        }
        if let Some(s) = self.editing.as_mut() {
            s.placed = cell;
        }
        let g = self.grid_rect;
        if let Some(holder) = self.content.last_mut() {
            crate::grid_common::place_editor_holder(holder.as_mut(), cell, g);
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// After the rows were listed again: an edit whose node left the list
    /// ends without writing (it never writes into another row).
    pub(super) fn follow_edit_node(&mut self) {
        let Some(node) = self.editing.as_ref().map(|s| s.node) else {
            return;
        };
        if self.row_of(node).is_none() {
            self.cancel_edit();
        }
    }

    /// The wheel scrolled with the editor open, as in the data grid: the
    /// editor follows its cell; if the cell left the view, the edit commits
    /// (or a refused value is dropped).
    pub(super) fn follow_editor(&mut self) {
        let Some((node, col)) = self.editing.as_ref().map(|s| (s.node, s.col)) else {
            return;
        };
        let cell = self.row_of(node).and_then(|row| {
            let mounted = self.mounted_rows().contains(&row);
            let cell = self.cell_rect(Some(row), col)?;
            let view = self.body()?.viewport();
            (mounted && !cell.intersect(view).is_empty()).then_some(cell)
        });
        let Some(cell) = cell else {
            if self.row_of(node).is_none() {
                // The node left the list: nothing is written into another row.
                self.cancel_edit();
            } else {
                self.finish_edit();
            }
            return;
        };
        if let Some(s) = self.editing.as_mut() {
            s.placed = cell;
        }
        let g = self.grid_rect;
        if let Some(holder) = self.content.last_mut() {
            crate::grid_common::place_editor_holder(holder.as_mut(), cell, g);
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }
}
