//! Copy, paste, cut and fill.

use super::*;

impl Md3DataGrid {
    /// TSV text of the range (or of the focused cell): the edit texts of the
    /// data columns.
    pub fn copy_selection(&self) -> String {
        if self.focus_row == 0 {
            return String::new();
        }
        let (rows, cols) = self.range_cells();
        let data = self.data.borrow();
        let dcs: Vec<usize> = cols
            .filter_map(|c| data.grid_cols.get(c).copied().flatten())
            .collect();
        let lines: Vec<Vec<String>> = rows
            .filter_map(|v| data.row_at(v - 1))
            .map(|row| {
                dcs.iter()
                    .filter_map(|dc| data.columns.get(*dc))
                    .map(|col| {
                        cell_edit_text(
                            &data.provider.cell(row, &col.id),
                            data.locale,
                            &data.calendar,
                        )
                    })
                    .collect()
            })
            .collect();
        to_delimited(&lines, '\t')
    }

    /// Ctrl+C: copies the range to the widgets clipboard.
    pub(super) fn copy_to_clipboard(&self) -> usize {
        let text = self.copy_selection();
        let (rows, cols) = self.range_cells();
        if let Err(e) = iron_controls::widget_kit::services::widget_clipboard().set_text(&text) {
            self.report_error(GridError::Clipboard(std::sync::Arc::new(e)));
            return 0;
        }
        let n = rows.len() * cols.len();
        announce(
            fill(self.strings.grid_copied_template, &[n.to_string().as_str()]),
            AccessibleLive::Polite,
        );
        n
    }

    /// Empties the editable cells of the range (Delete; Ctrl+X after
    /// copying). Returns how many changed.
    pub fn clear_selection_cells(&mut self) -> usize {
        if self.focus_row == 0 {
            return 0;
        }
        let (rows, cols) = self.range_cells();
        let mut edits = Vec::new();
        {
            let data = self.data.borrow();
            let editable = data.provider.is_editable();
            for v in rows {
                let Some(row) = data.row_at(v - 1) else {
                    continue;
                };
                for c in cols.clone() {
                    let Some(col) = data
                        .grid_cols
                        .get(c)
                        .copied()
                        .flatten()
                        .and_then(|dc| data.columns.get(dc))
                    else {
                        continue;
                    };
                    if !editable || col.editor.is_none() || col.validate(&CellValue::Empty).is_err()
                    {
                        continue;
                    }
                    let old = data.provider.cell(row, &col.id);
                    if old != CellValue::Empty {
                        edits.push(CellEdit {
                            row,
                            column: col.id.clone(),
                            old,
                            new: CellValue::Empty,
                        });
                    }
                }
            }
        }
        let n = edits.len();
        self.apply_batch(edits);
        n
    }

    /// Pastes TSV from the corner of the range (or of the focused cell). A single
    /// value over a range fills the range. Read-only columns are
    /// skipped; invalid values are counted and not written. A single batch
    /// in the history.
    pub fn paste_text(&mut self, text: &str) -> PasteReport {
        let start = iron_engine_core::time::Instant::now();
        let mut report = PasteReport::default();
        if self.focus_row == 0 || self.editing.is_some() {
            return report;
        }
        let mut block = parse_delimited(text, '\t');
        let (rows, cols) = self.range_cells();
        let single_value = match block.as_slice() {
            [row] => match row.as_slice() {
                [value] => Some(value.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(value) = single_value {
            block = (0..rows.len())
                .map(|_| vec![value.clone(); cols.len()])
                .collect();
        }
        let mut edits = Vec::new();
        {
            let data = self.data.borrow();
            let editable = data.provider.is_editable();
            let targets: Vec<usize> = data
                .grid_cols
                .get(cols.start.min(data.grid_cols.len())..)
                .unwrap_or_default()
                .iter()
                .filter_map(|gc| *gc)
                .collect();
            let first = data.page.start + rows.start - 1;
            let target_rows: Vec<usize> = (first..data.view_len())
                .filter_map(|i| match data.entry_abs(i) {
                    Some(ViewEntry::Row(r)) => Some(r),
                    _ => None,
                })
                .take(block.len())
                .collect();
            for (i, line) in block.iter().enumerate() {
                let Some(&row) = target_rows.get(i) else {
                    break;
                };
                for (j, field) in line.iter().enumerate() {
                    let Some(col) = targets.get(j).and_then(|dc| data.columns.get(*dc)) else {
                        break;
                    };
                    let Some(editor) = col.editor.as_ref().filter(|_| editable) else {
                        report.skipped += 1;
                        continue;
                    };
                    let value = parse_cell_text(editor, field, data.locale, &data.calendar)
                        .map_err(|e| e.to_string_in(data.locale))
                        .and_then(|v| col.validate(&v).map(|_| v));
                    match value {
                        Ok(new) => {
                            report.cells += 1;
                            let old = data.provider.cell(row, &col.id);
                            if old != new {
                                edits.push(CellEdit {
                                    row,
                                    column: col.id.clone(),
                                    old,
                                    new,
                                });
                            }
                        }
                        Err(_) => report.errors += 1,
                    }
                }
            }
        }
        self.apply_batch(edits);
        self.last_paste_micros = start.elapsed().as_micros() as u64;
        let mut text = fill(
            self.strings.grid_pasted_template,
            &[report.cells.to_string().as_str()],
        );
        if report.errors > 0 {
            text.push_str(&fill(
                self.strings.grid_paste_rejected_template,
                &[report.errors.to_string().as_str()],
            ));
        }
        announce(
            text,
            if report.errors > 0 {
                AccessibleLive::Assertive
            } else {
                AccessibleLive::Polite
            },
        );
        report
    }

    /// Ctrl+D: the first row of the range is copied down to the others; without a
    /// multi-row range, the row above is copied down to the focused cell.
    /// Returns how many cells changed.
    pub fn fill_down(&mut self) -> usize {
        if self.focus_row == 0 {
            return 0;
        }
        let (rows, cols) = self.range_cells();
        let (source, targets) = if rows.len() > 1 {
            (rows.start, rows.start + 1..rows.end)
        } else if rows.start > 1 {
            (rows.start - 1, rows.clone())
        } else {
            return 0;
        };
        let mut edits = Vec::new();
        {
            let data = self.data.borrow();
            let editable = data.provider.is_editable();
            let Some(src) = data.row_at(source - 1) else {
                return 0;
            };
            for c in cols {
                let Some(col) = data
                    .grid_cols
                    .get(c)
                    .copied()
                    .flatten()
                    .and_then(|dc| data.columns.get(dc))
                else {
                    continue;
                };
                if !editable || col.editor.is_none() {
                    continue;
                }
                let value = data.provider.cell(src, &col.id);
                if col.validate(&value).is_err() {
                    continue;
                }
                for v in targets.clone() {
                    let Some(row) = data.row_at(v - 1) else {
                        continue;
                    };
                    let old = data.provider.cell(row, &col.id);
                    if old != value {
                        edits.push(CellEdit {
                            row,
                            column: col.id.clone(),
                            old,
                            new: value.clone(),
                        });
                    }
                }
            }
        }
        let n = edits.len();
        self.apply_batch(edits);
        announce(
            fill(self.strings.grid_filled_template, &[n.to_string().as_str()]),
            AccessibleLive::Polite,
        );
        n
    }

    /// Editing and range shortcuts outside the editor. `None`: not theirs.
    pub(super) fn edit_shortcut(
        &mut self,
        key: KeyCode,
        shift: bool,
        ctrl: bool,
    ) -> Option<EventResponse> {
        let body = self.focus_row > 0;
        match key {
            KeyCode::Z if ctrl && shift => {
                self.redo();
            }
            KeyCode::Z if ctrl => {
                self.undo();
            }
            KeyCode::Y if ctrl => {
                self.redo();
            }
            KeyCode::C if ctrl && body => {
                self.copy_to_clipboard();
            }
            KeyCode::X if ctrl && body => {
                self.copy_to_clipboard();
                self.clear_selection_cells();
            }
            KeyCode::V if ctrl && body => {
                self.paste_from_clipboard();
            }
            KeyCode::D if ctrl && body => {
                self.fill_down();
            }
            KeyCode::Delete if body => {
                self.clear_selection_cells();
            }
            KeyCode::F2 if body => {
                self.begin_edit();
            }
            KeyCode::Enter if body && !shift => {
                let editable = self
                    .data_col(self.focus_col)
                    .is_some_and(|dc| self.is_editable_col(dc));
                if !editable {
                    return None;
                }
                self.begin_edit();
            }
            _ => return None,
        }
        Some(EventResponse::Consumed)
    }

    /// Extension of the range by Shift+arrows in the body.
    pub(super) fn range_key(&mut self, key: KeyCode, shift: bool) -> bool {
        let nav = matches!(
            key,
            KeyCode::ArrowUp
                | KeyCode::ArrowDown
                | KeyCode::ArrowLeft
                | KeyCode::ArrowRight
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
        );
        if !nav {
            return false;
        }
        if !shift || self.focus_row == 0 {
            self.anchor = None;
            return false;
        }
        let (r, c) = (self.focus_row, self.focus_col);
        let (anchor_row, _) = *self.anchor.get_or_insert((r, c));
        let rows = self.page_range().len();
        let last = self.total_cols().saturating_sub(1);
        let target = match key {
            KeyCode::ArrowUp => (r.saturating_sub(1).max(1), c),
            KeyCode::ArrowDown => ((r + 1).min(rows), c),
            KeyCode::ArrowLeft => (r, c.saturating_sub(1)),
            KeyCode::ArrowRight => (r, (c + 1).min(last)),
            KeyCode::Home => (r, 0),
            KeyCode::End => (r, last),
            KeyCode::PageDown => ((r + self.rows_per_page()).min(rows), c),
            _ => (r.saturating_sub(self.rows_per_page()).max(1), c),
        };
        self.move_focus(target.0, target.1);
        // The keys that move the focus row also mark the row interval.
        if matches!(
            key,
            KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::PageUp | KeyCode::PageDown
        ) {
            self.select_row_interval(anchor_row, self.focus_row, false);
        }
        true
    }

    /// Validation error bubble, right below the cell being edited.
    pub(super) fn error_tip(&self) -> Option<(LayoutRect, String)> {
        let text = self.editing.as_ref()?.error.clone()?;
        let cell = self.cell_rect(self.focus_row, self.focus_col)?;
        let style = self.metrics.type_style(TypeRole::BodySmall);
        let w = styled_text_width(&text, &style) + 16.0;
        let h = self.metrics.text_height(24.0);
        Some((
            LayoutRect::new(cell.x, cell.y + cell.height + 4.0, w, h),
            text,
        ))
    }

    pub(super) fn in_range(&self, view: usize, col: usize) -> bool {
        if self.anchor.is_none() {
            return false;
        }
        let (rows, cols) = self.range_cells();
        rows.contains(&(view + 1)) && cols.contains(&col)
    }
}
