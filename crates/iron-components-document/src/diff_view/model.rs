//! `Model`: the state shared by the view, its row provider and the row
//! widgets (rows, geometry, horizontal scroll and selection).
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;
use iron_engine_core::core::interaction::TOUCH_TARGET_DP;

/// State shared by the view, its row provider and the row widgets.
#[derive(Debug)]
pub(super) struct Model {
    pub(super) doc: DiffDoc,
    pub(super) rows: Vec<Row>,
    pub(super) changes: Vec<usize>,
    pub(super) mode: DiffMode,
    pub(super) context: usize,
    pub(super) expanded: HashSet<usize>,
    pub(super) strings: &'static UiStrings,
    pub(super) metrics: UiMetrics,
    pub(super) rtl: bool,
    /// Width of one digit of the code font and of a line-number column.
    pub(super) digit: f32,
    pub(super) gutter: f32,
    /// Width of the widest line of code (for the horizontal scroll), and
    /// what it was measured for: input, font size and font revision.
    pub(super) code_width: f32,
    pub(super) width_key: Option<(u64, u32, u64)>,
    /// Horizontal offset of the code, shared by every row and both panes.
    pub(super) hscroll: ScrollController,
    pub(super) selection: Option<Selection>,
}

impl Model {
    pub(super) fn new(mode: DiffMode, context: usize) -> Self {
        let mut model = Self {
            doc: DiffDoc::default(),
            rows: Vec::new(),
            changes: Vec::new(),
            mode,
            context,
            expanded: HashSet::new(),
            strings: <&UiStrings>::default(),
            metrics: UiMetrics::default(),
            rtl: false,
            digit: 8.0,
            gutter: 0.0,
            code_width: 0.0,
            width_key: None,
            hscroll: ScrollController::new()
                .with_horizontal(true)
                .with_vertical(false),
            selection: None,
        };
        model.measure();
        model
    }

    /// Where the text of a pane starts (offset from the pane's start).
    pub(super) fn text_offset(&self, mode: DiffMode) -> f32 {
        let numbers = match mode {
            DiffMode::Inline => 2.0,
            DiffMode::SideBySide => 1.0,
        };
        let diff = self.diff();
        self.gutter * numbers + diff.sign + diff.padding * 0.5
    }

    /// The panes of `rect` (a row or the list viewport), mirrored in RTL.
    pub(super) fn panes(&self, rect: LayoutRect) -> Vec<(Pane, LayoutRect)> {
        match self.mode {
            DiffMode::Inline => vec![(Pane::Inline, rect)],
            DiffMode::SideBySide => {
                let half = rect.width * 0.5;
                vec![
                    (Pane::Old, place(rect, self.rtl, 0.0, half)),
                    (Pane::New, place(rect, self.rtl, half, half)),
                ]
            }
        }
    }

    /// The area of `column` where code is drawn (after the gutter, mirrored).
    pub(super) fn text_area(&self, column: LayoutRect, mode: DiffMode) -> LayoutRect {
        let offset = self.text_offset(mode).min(column.width);
        let width = (column.width - offset).max(0.0);
        let x = if self.rtl {
            column.x
        } else {
            column.x + offset
        };
        LayoutRect::new(x, column.y, width, column.height)
    }

    /// Left edge of the code in `column`, horizontal scroll applied: code
    /// always reads left to right, so in RTL it ends where the mirrored
    /// column's text area ends and the scroll moves it to the right.
    pub(super) fn code_x(&self, column: LayoutRect, mode: DiffMode, text_width: f32) -> f32 {
        let offset = self.text_offset(mode);
        let scroll = self.hscroll.offset_x();
        if self.rtl {
            column.x + column.width - offset - text_width + scroll
        } else {
            column.x + offset - scroll
        }
    }

    /// Updates the horizontal extents for a list `width` wide. `true` if the
    /// offset changed (clamped).
    pub(super) fn update_hscroll(&mut self, width: f32) -> bool {
        let pane = match self.mode {
            DiffMode::Inline => width,
            DiffMode::SideBySide => width * 0.5,
        };
        let area = (pane - self.text_offset(self.mode)).max(0.0);
        let widest = self.widest_line();
        let content = if widest > 0.0 {
            widest + self.diff().padding
        } else {
            0.0
        };
        self.hscroll.set_extents((area, 0.0), (content, 0.0))
    }

    /// Diff line a pane of row `index` shows.
    pub(super) fn line_of(&self, index: usize, pane: Pane) -> Option<usize> {
        match (self.rows.get(index)?, pane) {
            (Row::Line(i), Pane::Inline) => Some(*i),
            (Row::Pair(old, _), Pane::Old) => *old,
            (Row::Pair(_, new), Pane::New) => *new,
            _ => None,
        }
    }

    /// Selected bytes of the line in a pane of row `index`.
    pub(super) fn selected_in(&self, index: usize, pane: Pane) -> Option<std::ops::Range<usize>> {
        let selection = self.selection.filter(|s| s.pane == pane && !s.is_empty())?;
        let (start, end) = selection.ordered();
        if index < start.row || index > end.row {
            return None;
        }
        let len = self.line(self.line_of(index, pane)?)?.text.len();
        let from = if index == start.row {
            start.byte.min(len)
        } else {
            0
        };
        let to = if index == end.row {
            end.byte.min(len)
        } else {
            len
        };
        (from < to || (from == to && index < end.row)).then_some(from..to)
    }

    /// Row `delta` lines away from `row` that shows a line in `pane`
    /// (folds, titles and empty sides are skipped; clamped at the ends).
    /// `delta == 0`: `row` itself or the nearest such row.
    pub(super) fn step_row(&self, row: usize, delta: isize, pane: Pane) -> Option<usize> {
        let has = |i: usize| self.line_of(i, pane).is_some();
        let len = self.rows.len();
        if delta == 0 {
            return (row..len)
                .find(|i| has(*i))
                .or_else(|| (0..row.min(len)).rev().find(|i| has(*i)));
        }
        let mut found = None;
        let mut left = delta.unsigned_abs();
        let mut i = row;
        while left > 0 {
            let next = if delta > 0 {
                i.checked_add(1).filter(|n| *n < len)
            } else {
                i.checked_sub(1)
            };
            let Some(next) = next else {
                break;
            };
            i = next;
            if has(i) {
                found = Some(i);
                left -= 1;
            }
        }
        found
    }

    /// The folded run at row `index` is inside a selection that spans more
    /// than one row: its hidden lines are copied.
    pub(super) fn fold_selected(&self, index: usize) -> Option<std::ops::Range<usize>> {
        let Some(Row::Fold { start, len }) = self.rows.get(index) else {
            return None;
        };
        let selection = self.selection.filter(|s| !s.is_empty())?;
        let (from, to) = selection.ordered();
        (from.row != to.row && (from.row..=to.row).contains(&index)).then(|| *start..start + len)
    }

    /// Selected text: the selected part of each line shown, one per row,
    /// plus the hidden lines of a folded run inside the selection; without
    /// line numbers, signs or titles.
    pub(super) fn selected_text(&self) -> Option<String> {
        let selection = self.selection.filter(|s| !s.is_empty())?;
        let (start, end) = selection.ordered();
        let mut parts = Vec::new();
        for index in start.row..=end.row.min(self.rows.len().saturating_sub(1)) {
            if let Some(hidden) = self.fold_selected(index) {
                parts.extend(hidden.filter_map(|i| self.line(i)).map(|l| l.text.as_str()));
                continue;
            }
            let Some(range) = self.selected_in(index, selection.pane) else {
                continue;
            };
            let Some(line) = self
                .line_of(index, selection.pane)
                .and_then(|i| self.line(i))
            else {
                continue;
            };
            parts.push(line.text.get(range).unwrap_or_default());
        }
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    pub(super) fn font_size(&self) -> u32 {
        self.metrics.font_size(CODE_PT)
    }

    /// The sizes of the theme in force.
    pub(super) fn diff(&self) -> md3_design::DiffMetrics {
        self.metrics.components().diff
    }

    pub(super) fn row_height(&self) -> f32 {
        Self::row_height_in(&self.metrics)
    }

    /// Height of a row of text under `metrics`.
    fn row_height_in(metrics: &UiMetrics) -> f32 {
        metrics
            .text_height(metrics.components().diff.row)
            .max(metrics.font_size(CODE_PT) as f32)
            .ceil()
    }

    /// Height of `row`: a fold is pressed, so it is never lower than a
    /// pointer target; the rows of text keep the line height.
    pub(super) fn height_of(&self, row: Row) -> f32 {
        match row {
            Row::Fold { .. } => self.row_height().max(FOLD_MIN_HEIGHT_DP),
            _ => self.row_height(),
        }
    }

    /// How far above and below the fold at `index` a finger still opens it: up
    /// to half a touch target from its center, over the row next to it, and
    /// half of that row when there is a fold past it too. Zero for other rows.
    pub(super) fn fold_reach(&self, index: usize) -> (f32, f32) {
        let height_at = |i: usize| self.rows.get(i).map(|row| self.height_of(*row));
        let is_fold = |i: usize| matches!(self.rows.get(i), Some(Row::Fold { .. }));
        if !is_fold(index) {
            return (0.0, 0.0);
        }
        let own = height_at(index).unwrap_or_default();
        let most = (TOUCH_TARGET_DP - own).max(0.0) * 0.5;
        let over = |next: Option<usize>, past: Option<usize>| {
            let Some(next) = next.filter(|i| !is_fold(*i)) else {
                return 0.0;
            };
            let row = height_at(next).unwrap_or_default();
            let shared = past.is_some_and(is_fold);
            most.min(if shared { row * 0.5 } else { row })
        };
        (
            over(index.checked_sub(1), index.checked_sub(2)),
            over(index.checked_add(1), index.checked_add(2)),
        )
    }

    /// Column widths for the current font and line numbers.
    pub(super) fn measure(&mut self) {
        self.digit = TextLayout::shape("0", self.font_size()).width.max(1.0);
        let max_no = self
            .doc
            .lines
            .iter()
            .filter_map(|l| l.old_no.max(l.new_no))
            .max()
            .unwrap_or(0);
        let digits = max_no.max(99).to_string().len() as f32;
        self.gutter = digits * self.digit + self.diff().padding * 2.0;
    }

    /// Exact width of the widest line, every line shaped once per input,
    /// font size and font revision, then cached. Read by layout only (the
    /// horizontal extents), so nothing runs at rest.
    fn widest_line(&mut self) -> f32 {
        let size = self.font_size();
        let key = (
            self.doc.fingerprint,
            size,
            TextLayout::synced_font_revision(),
        );
        if self.width_key != Some(key) {
            self.code_width = self
                .doc
                .lines
                .iter()
                .map(|l| TextLayout::shape(&l.text, size).width)
                .fold(0.0, f32::max);
            self.width_key = Some(key);
        }
        self.code_width
    }
    pub(super) fn rebuild(&mut self) {
        let (rows, changes) = build_rows(&self.doc, self.mode, self.context, &self.expanded);
        self.rows = rows;
        self.changes = changes;
        // Row indices changed meaning.
        self.selection = None;
    }

    pub(super) fn line(&self, index: usize) -> Option<&DiffLine> {
        self.doc.lines.get(index)
    }

    fn spoken_line(&self, index: usize) -> String {
        let Some(line) = self.line(index) else {
            return String::new();
        };
        // A blank line still has a name for the screen reader.
        let text = if line.text.trim().is_empty() {
            self.strings.diff_blank_line
        } else {
            line.text.as_str()
        };
        match line.kind {
            DiffKind::Insert => format!("{}: {text}", self.strings.diff_added_line),
            DiffKind::Delete => format!("{}: {text}", self.strings.diff_removed_line),
            DiffKind::Equal => text.to_string(),
        }
    }

    pub(super) fn summary(&self, index: usize) -> String {
        match self.rows.get(index) {
            Some(Row::Line(i)) => self.spoken_line(*i),
            Some(Row::Pair(Some(old), Some(new))) if old == new => self.spoken_line(*old),
            Some(Row::Pair(old, new)) => [*old, *new]
                .into_iter()
                .flatten()
                .map(|i| self.spoken_line(i))
                .collect::<Vec<_>>()
                .join(". "),
            Some(Row::Fold { len, .. }) => self.fold_label(*len),
            Some(Row::Header(h)) => self
                .doc
                .headers
                .get(*h)
                .map(|h| h.text.clone())
                .unwrap_or_default(),
            None => String::new(),
        }
    }

    pub(super) fn fold_label(&self, len: usize) -> String {
        iron_engine_core::locale::fill(self.strings.diff_unchanged_template, &[&len.to_string()])
    }
}
