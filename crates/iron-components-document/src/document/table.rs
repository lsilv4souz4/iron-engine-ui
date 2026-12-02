//! Tables (GFM) in `Md3DocumentEditor`.
//!
//! The model stores the table as consecutive [`BlockKind::TableCell`]
//! blocks (column 0 starts a row; row 0 is the header). The editor draws
//! the grid: the cells of a row sit side by side, each with its own
//! layout (column width), and the row height (the largest of the
//! cells) is all stored in the row's last cell in the height index —
//! the others have height 0, so all start at the same top. Editing a
//! cell lays out only that cell again.
//!
//! Keyboard (APG grid pattern): Tab and Shift+Tab go to the next and to
//! the previous cell (with its text selected); Tab on the last cell
//! (and Shift+Tab on the first) lets focus leave the editor; Enter goes to the
//! cell below (on the last row, it opens a new row); up and down arrows
//! move through the rows of the same column. Backspace at the start and
//! Delete at the end of a cell do not merge cells; a selection that spans more than
//! one cell only deletes text, never the structure. The row and
//! column commands are one undo step each.

use super::*;
use crate::rich_text::{CellAlign, Span};

/// Horizontal inner margin of the cell.
pub(super) const CELL_PAD_X: f32 = 8.0;
/// Vertical inner margin of the cell.
pub(super) const CELL_PAD_Y: f32 = 6.0;

/// A table of the document: blocks `start..end` and number of columns (those of the
/// header).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TableInfo {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) columns: usize,
}

/// Position of a cell in the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CellAt {
    pub(super) table: TableInfo,
    pub(super) row: usize,
    pub(super) column: usize,
    /// Blocks of the row (`row_start..row_end`).
    pub(super) row_start: usize,
    pub(super) row_end: usize,
}

fn column_of(block: &Block) -> Option<usize> {
    match block.kind {
        BlockKind::TableCell { column, .. } => Some(usize::from(column)),
        _ => None,
    }
}

impl Md3DocumentEditor {
    pub(super) fn is_cell(&self, index: usize) -> bool {
        self.model.block(index).and_then(column_of).is_some()
    }

    /// Table that contains block `index` (kept until the next change
    /// of the document).
    pub(super) fn table_at(&self, index: usize) -> Option<TableInfo> {
        self.model.block(index).and_then(column_of)?;
        let revision = self.model.revision();
        {
            let cache = self.tables.borrow();
            if cache.0 == revision {
                if let Some(t) = cache.1.iter().find(|t| (t.start..t.end).contains(&index)) {
                    return Some(*t);
                }
            }
        }
        let blocks = self.model.blocks();
        let mut start = index;
        while start > 0 && blocks.get(start - 1).and_then(column_of).is_some() {
            start -= 1;
        }
        let mut end = index + 1;
        while blocks.get(end).and_then(column_of).is_some() {
            end += 1;
        }
        let mut columns = 1;
        for i in start + 1..end {
            if blocks.get(i).and_then(column_of) == Some(0) {
                break;
            }
            columns += 1;
        }
        let info = TableInfo {
            start,
            end,
            columns,
        };
        let mut cache = self.tables.borrow_mut();
        if cache.0 != revision {
            *cache = (revision, Vec::new());
        }
        cache.1.push(info);
        Some(info)
    }

    /// Row and column of cell `index`.
    pub(super) fn cell_at(&self, index: usize) -> Option<CellAt> {
        let table = self.table_at(index)?;
        let blocks = self.model.blocks();
        let starts_row =
            |i: usize| i == table.start || blocks.get(i).and_then(column_of) == Some(0);
        let mut row_start = index;
        while row_start > table.start && !starts_row(row_start) {
            row_start -= 1;
        }
        let mut row_end = index + 1;
        while row_end < table.end && !starts_row(row_end) {
            row_end += 1;
        }
        let row = (table.start..row_start).filter(|&i| starts_row(i)).count();
        Some(CellAt {
            table,
            row,
            column: index - row_start,
            row_start,
            row_end,
        })
    }

    /// Block of the cell at row `row`, column `column` (the last of the row,
    /// if the row has fewer columns).
    pub(super) fn cell_index(&self, table: TableInfo, row: usize, column: usize) -> Option<usize> {
        let blocks = self.model.blocks();
        let mut r = 0;
        let mut i = table.start;
        while i < table.end {
            let mut end = i + 1;
            while end < table.end && blocks.get(end).and_then(column_of) != Some(0) {
                end += 1;
            }
            if r == row {
                return Some((i + column).min(end - 1));
            }
            r += 1;
            i = end;
        }
        None
    }

    /// Width of a table column at layout width `width`.
    pub(super) fn column_width(table: TableInfo, width: f32) -> f32 {
        (width / table.columns.max(1) as f32).max(24.0)
    }

    /// Layout of cell `index` (column width, shifted to its
    /// column) and the row height updated in the height index.
    pub(super) fn cell_layout(&self, index: usize, cell: CellAt, width: f32) -> Option<RichLayout> {
        let block = self.model.block(index)?.clone();
        let col_w = Self::column_width(cell.table, width);
        let mut layout = RichLayout::compute(
            &RichText {
                blocks: vec![block],
            },
            (col_w - 2.0 * CELL_PAD_X).max(1.0),
            &self.metrics,
            self.rtl,
        );
        let dx = col_w * cell.column as f32 + CELL_PAD_X;
        for line in &mut layout.lines {
            line.top += CELL_PAD_Y;
            line.baseline += CELL_PAD_Y;
            for frag in &mut line.frags {
                frag.x += dx;
            }
        }
        if let Some(geom) = layout.blocks.first_mut() {
            geom.indent += dx;
            geom.bottom += 2.0 * CELL_PAD_Y;
            geom.height += 2.0 * CELL_PAD_Y;
        }
        layout.height += 2.0 * CELL_PAD_Y;
        layout.width = width;
        Some(layout)
    }

    /// Height of the row of cell `cell` (the largest of the cells already laid out;
    /// lays out the missing ones), stored in the last cell; the others stay 0.
    pub(super) fn settle_row(&self, cell: CellAt) {
        let mut row_h: f32 = 0.0;
        for i in cell.row_start..cell.row_end {
            let cached = self.cache.borrow().layouts.get(i).cloned().flatten();
            let h = match cached {
                Some(l) => l.height,
                None => self.layout_of(i).map_or(0.0, |l| l.height),
            };
            row_h = row_h.max(h);
        }
        // After the last row, the space between blocks.
        let gap = if cell.row_end == cell.table.end {
            GAP
        } else {
            0.0
        };
        let mut c = self.cache.borrow_mut();
        for i in cell.row_start..cell.row_end {
            let h = if i + 1 == cell.row_end {
                f64::from(row_h + gap)
            } else {
                0.0
            };
            c.heights.set(i, h);
        }
    }

    /// Height of the row (without the space after) of a cell already laid out.
    pub(super) fn row_height(&self, cell: CellAt) -> f32 {
        let gap = if cell.row_end == cell.table.end {
            GAP
        } else {
            0.0
        };
        (self.cache.borrow().heights.get(cell.row_end - 1) as f32 - gap).max(0.0)
    }

    /// Grid of cell `index` on screen: rectangle with border and header
    /// background.
    pub(super) fn paint_cell_frame(
        &self,
        index: usize,
        x0: f32,
        y: f32,
        clip: LayoutRect,
        s: &md3_design::color::DynamicScheme,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(cell) = self.cell_at(index) else {
            return;
        };
        let width = self.cache.borrow().width;
        let col_w = Self::column_width(cell.table, width);
        let fill = if cell.row == 0 {
            s.surface_container_high
        } else {
            md3_design::color::Argb::TRANSPARENT
        };
        // The empty cell of a short row takes the rest of the row.
        let w = if index + 1 == cell.row_end {
            col_w * (cell.table.columns - cell.column).max(1) as f32
        } else {
            col_w
        };
        out.push(iron_controls::widget_kit::expressive_support::shape(
            LayoutRect::new(x0 + col_w * cell.column as f32, y, w, self.row_height(cell)),
            clip,
            [0.0; 4],
            fill,
            s.outline_variant,
            1.0,
        ));
    }

    // ------------------------------------------------------ keyboard

    /// Tab / Shift+Tab in a cell: next / previous cell, with its
    /// text selected. `None` when the caret is not in a table;
    /// `Some(false)` on the last (first) cell: focus leaves.
    pub(super) fn table_tab(&mut self, backward: bool) -> Option<bool> {
        let at = self.caret;
        let cell = self.cell_at(at.block)?;
        let target = if backward {
            (at.block > cell.table.start).then(|| at.block - 1)
        } else {
            (at.block + 1 < cell.table.end).then_some(at.block + 1)
        };
        let Some(target) = target else {
            return Some(false);
        };
        let len = self.model.block(target).map_or(0, Block::len);
        self.anchor = RichPos::new(target, 0);
        self.move_to(RichPos::new(target, len), true, false);
        Some(true)
    }

    /// Enter in a cell: cell below; on the last row, opens a
    /// new row (one undo step).
    pub(super) fn table_enter(&mut self, at: RichPos) -> bool {
        let Some(cell) = self.cell_at(at.block) else {
            return false;
        };
        if self
            .cell_index(cell.table, cell.row + 1, cell.column)
            .is_none()
        {
            self.insert_table_row(true);
        }
        let below = self
            .cell_at(self.caret.block)
            .and_then(|c| self.cell_index(c.table, cell.row + 1, cell.column));
        if let Some(i) = below {
            let len = self.model.block(i).map_or(0, Block::len);
            self.move_to(RichPos::new(i, len), false, false);
        }
        true
    }

    /// Target of an up/down arrow leaving cell `index` through the
    /// edge: the cell of the same column in the neighboring row, or the block before or
    /// after the table.
    pub(super) fn table_vertical_target(&self, index: usize, down: bool) -> Option<usize> {
        let cell = self.cell_at(index)?;
        let row = if down {
            cell.row + 1
        } else {
            cell.row.checked_sub(1)?
        };
        match self.cell_index(cell.table, row, cell.column) {
            Some(i) => Some(i),
            None if down => (cell.table.end < self.model.len()).then_some(cell.table.end),
            None => None,
        }
        .or_else(|| (!down).then(|| cell.table.start.checked_sub(1)).flatten())
    }

    /// The range `a..b` passes through a table cell and leaves it.
    pub(super) fn crosses_table(&self, a: RichPos, b: RichPos) -> bool {
        a.block != b.block && (a.block..=b.block).any(|i| self.is_cell(i))
    }

    /// Deletes the text of `a..b` without removing or merging blocks (selection
    /// that spans cells: the table structure stays). One step.
    pub(super) fn clear_across(&mut self, a: RichPos, b: RichPos) {
        let (a, b) = order(a, b);
        let mut new = Vec::new();
        for i in a.block..=b.block {
            let Some(block) = self.model.block(i) else {
                break;
            };
            if block.kind.is_raw() {
                new.push(block.clone());
                continue;
            }
            let from = if i == a.block { a.offset } else { 0 };
            let to = if i == b.block { b.offset } else { block.len() };
            let mut spans = Vec::new();
            let mut at = 0;
            for span in &block.spans {
                let end = at + span.text.len();
                let keep: String = span
                    .text
                    .char_indices()
                    .filter(|(k, _)| at + k < from || at + k >= to)
                    .map(|(_, c)| c)
                    .collect();
                if !keep.is_empty() {
                    spans.push(Span {
                        text: keep,
                        style: span.style.clone(),
                    });
                }
                at = end;
            }
            model::normalize(&mut spans);
            let mut b2 = block.clone();
            b2.spans = spans;
            new.push(b2);
        }
        self.model.break_coalescing();
        self.model
            .replace_blocks_selecting(a.block, new.len(), new, (a, b), (a, a));
        self.anchor = a;
        self.caret = a;
        self.after_edit();
    }

    // ------------------------------------------------------ commands

    /// Rows of the table (cells with the column and header recomputed from
    /// the position) and the alignment of each column.
    fn table_grid(&self, table: TableInfo) -> (Vec<Vec<Block>>, Vec<CellAlign>) {
        let mut rows: Vec<Vec<Block>> = Vec::new();
        let mut aligns = Vec::new();
        for i in table.start..table.end {
            let Some(block) = self.model.block(i) else {
                break;
            };
            if column_of(block) == Some(0) || rows.is_empty() {
                rows.push(Vec::new());
            }
            if rows.len() == 1 {
                if let BlockKind::TableCell { align, .. } = block.kind {
                    aligns.push(align);
                }
            }
            if let Some(r) = rows.last_mut() {
                r.push(block.clone());
            }
        }
        (rows, aligns)
    }

    /// Replaces the table with `rows` (one step) with the caret in the cell
    /// (`row`, `column`).
    fn set_table(
        &mut self,
        table: TableInfo,
        rows: Vec<Vec<Block>>,
        aligns: &[CellAlign],
        row: usize,
        column: usize,
    ) {
        let mut blocks = Vec::new();
        let mut caret = RichPos::new(table.start, 0);
        for (r, cells) in rows.iter().enumerate() {
            for (c, cell) in cells.iter().enumerate() {
                if r == row.min(rows.len().saturating_sub(1))
                    && c == column.min(cells.len().saturating_sub(1))
                {
                    caret = RichPos::new(table.start + blocks.len(), cell.len());
                }
                let mut cell = cell.clone();
                cell.kind = BlockKind::TableCell {
                    column: c.min(usize::from(u16::MAX)) as u16,
                    header: r == 0,
                    align: aligns.get(c).copied().unwrap_or_default(),
                };
                blocks.push(cell);
            }
        }
        if blocks.is_empty() {
            caret = RichPos::new(table.start, 0);
        }
        let before = self.selection();
        self.model.break_coalescing();
        self.model.replace_blocks_selecting(
            table.start,
            table.end - table.start,
            blocks,
            before,
            (caret, caret),
        );
        self.anchor = self.model.clamp(caret);
        self.caret = self.anchor;
        self.after_edit();
        self.model.break_coalescing();
    }

    fn empty_cell() -> Block {
        Block::table_cell(0, false, CellAlign::None, std::iter::empty::<Span>())
    }

    /// Inserts an empty row below (`below`) or above the caret's
    /// row; above the header, the new row becomes the header. One step.
    pub fn insert_table_row(&mut self, below: bool) {
        let Some(cell) = self.cell_at(self.caret.block).filter(|_| !self.readonly) else {
            return;
        };
        let (mut rows, aligns) = self.table_grid(cell.table);
        let at = if below { cell.row + 1 } else { cell.row };
        let columns = cell.table.columns;
        rows.insert(
            at.min(rows.len()),
            (0..columns).map(|_| Self::empty_cell()).collect(),
        );
        self.set_table(cell.table, rows, &aligns, at, cell.column);
    }
    /// Removes the caret's row (the last remaining row takes the table
    /// with it). One step.
    pub fn remove_table_row(&mut self) {
        let Some(cell) = self.cell_at(self.caret.block).filter(|_| !self.readonly) else {
            return;
        };
        let (mut rows, aligns) = self.table_grid(cell.table);
        if cell.row < rows.len() {
            rows.remove(cell.row);
        }
        self.set_table(cell.table, rows, &aligns, cell.row, cell.column);
    }
    /// Inserts an empty column after (`after`) or before the caret's
    /// column. One step.
    pub fn insert_table_column(&mut self, after: bool) {
        let Some(cell) = self.cell_at(self.caret.block).filter(|_| !self.readonly) else {
            return;
        };
        let (mut rows, mut aligns) = self.table_grid(cell.table);
        let at = if after { cell.column + 1 } else { cell.column };
        for r in &mut rows {
            r.insert(at.min(r.len()), Self::empty_cell());
        }
        aligns.insert(at.min(aligns.len()), CellAlign::None);
        self.set_table(cell.table, rows, &aligns, cell.row, at);
    }
    /// Removes the caret's column (the last remaining column takes the
    /// table with it). One step.
    pub fn remove_table_column(&mut self) {
        let Some(cell) = self.cell_at(self.caret.block).filter(|_| !self.readonly) else {
            return;
        };
        let (mut rows, mut aligns) = self.table_grid(cell.table);
        for r in &mut rows {
            if cell.column < r.len() {
                r.remove(cell.column);
            }
        }
        rows.retain(|r| !r.is_empty());
        if cell.column < aligns.len() {
            aligns.remove(cell.column);
        }
        self.set_table(
            cell.table,
            rows,
            &aligns,
            cell.row,
            cell.column.saturating_sub(1),
        );
    }
    /// Position (row, column) of the caret's cell, if it is in a
    /// table (row 0 = header).
    pub fn caret_table_cell(&self) -> Option<(usize, usize)> {
        self.cell_at(self.caret.block).map(|c| (c.row, c.column))
    }

    // ------------------------------------------------------ accessibility

    /// Nodes of the table, of the rows and of the visible cells.
    pub(super) fn table_nodes(&self, view: LayoutRect, out: &mut Vec<AccessibleNode>) {
        let (first, last) = self.visible.get();
        let mut i = first;
        while i < last.min(self.model.len()) {
            let Some(table) = self.table_at(i) else {
                i += 1;
                continue;
            };
            let mut ids = self.node_ids.borrow_mut();
            let mut id_of = |key: usize| *ids.entry(key).or_insert_with(WidgetId::next);
            // Stable keys: block + offset per role.
            let top = view.y + (self.top_of(table.start) - self.scroll_y) as f32;
            let bottom = view.y + (self.top_of(table.end) - self.scroll_y) as f32;
            let width = self.cache.borrow().width;
            let rows = (table.start..table.end)
                .filter(|&k| k == table.start || self.model.block(k).and_then(column_of) == Some(0))
                .count();
            out.push(
                AccessibleNode::new(
                    id_of(usize::MAX - table.start),
                    AccessibilityRole::Table,
                    LayoutRect::new(view.x, top, width, (bottom - top).max(1.0)),
                )
                .with_label(self.strings.doc_table)
                .with_description(Some(self.strings.doc_table_hint.to_owned())),
            );
            drop(ids);
            let mut row = 0;
            let mut k = table.start;
            while k < table.end {
                let Some(cell) = self.cell_at(k) else {
                    break;
                };
                let y = view.y + (self.top_of(k) - self.scroll_y) as f32;
                let h = self.row_height(cell);
                let col_w = Self::column_width(table, width);
                let mut ids = self.node_ids.borrow_mut();
                let mut id_of = |key: usize| *ids.entry(key).or_insert_with(WidgetId::next);
                out.push(
                    AccessibleNode::new(
                        id_of(usize::MAX / 2 - k),
                        AccessibilityRole::Row,
                        LayoutRect::new(view.x, y, width, h.max(1.0)),
                    )
                    .with_position(row + 1, rows),
                );
                for c in cell.row_start..cell.row_end {
                    let role = if row == 0 {
                        AccessibilityRole::ColumnHeader
                    } else {
                        AccessibilityRole::Cell
                    };
                    let column = c - cell.row_start;
                    let focused = self.focused && self.caret.block == c;
                    out.push(
                        AccessibleNode::new(
                            id_of(c),
                            role,
                            LayoutRect::new(view.x + col_w * column as f32, y, col_w, h.max(1.0)),
                        )
                        .with_value(self.model.block(c).map(Block::text).unwrap_or_default())
                        .with_cell(row, column)
                        .with_focused(focused),
                    );
                }
                drop(ids);
                row += 1;
                k = cell.row_end;
            }
            i = table.end;
        }
    }
}
