//! The row builder: turns a `DiffDoc` into the shown rows (titles, lines,
//! side-by-side pairs and folded runs of equal lines).
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;

/// One row of the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    /// A line (inline mode).
    Line(usize),
    /// Old and new line face to face (side-by-side mode).
    Pair(Option<usize>, Option<usize>),
    /// Folded run of equal lines `start..start + len`.
    Fold { start: usize, len: usize },
    /// File or hunk title (index into the headers).
    Header(usize),
}

impl Row {
    pub(super) fn key(self) -> u64 {
        let (index, tag) = match self {
            Self::Line(i) => (i, 1),
            Self::Pair(old, new) => (old.or(new).unwrap_or(0), 2),
            Self::Fold { start, .. } => (start, 3),
            Self::Header(h) => (h, 4),
        };
        ((index as u64) << 3) | tag
    }
}

/// The rows of `doc` for a mode, a context and the expanded runs; also the
/// rows where each change block starts.
pub(super) fn build_rows(
    doc: &DiffDoc,
    mode: DiffMode,
    context: usize,
    expanded: &HashSet<usize>,
) -> (Vec<Row>, Vec<usize>) {
    let mut builder = RowBuilder {
        lines: &doc.lines,
        mode,
        context,
        expanded,
        rows: Vec::with_capacity(doc.lines.len().min(65_536)),
        changes: Vec::new(),
    };
    let mut cursor = 0;
    for (index, header) in doc.headers.iter().enumerate() {
        builder.segment(cursor, header.at);
        builder.rows.push(Row::Header(index));
        cursor = header.at.max(cursor);
    }
    builder.segment(cursor, doc.lines.len());
    (builder.rows, builder.changes)
}

struct RowBuilder<'a> {
    lines: &'a [DiffLine],
    mode: DiffMode,
    context: usize,
    expanded: &'a HashSet<usize>,
    rows: Vec<Row>,
    changes: Vec<usize>,
}

impl RowBuilder<'_> {
    fn is_change(&self, i: usize) -> bool {
        self.lines.get(i).is_some_and(DiffLine::is_change)
    }

    fn equal(&mut self, i: usize) {
        self.rows.push(match self.mode {
            DiffMode::Inline => Row::Line(i),
            DiffMode::SideBySide => Row::Pair(Some(i), Some(i)),
        });
    }

    fn segment(&mut self, start: usize, end: usize) {
        let mut i = start;
        while i < end {
            let change = self.is_change(i);
            let mut j = i;
            while j < end && self.is_change(j) == change {
                j += 1;
            }
            if change {
                self.changes.push(self.rows.len());
                self.change_block(i, j);
            } else {
                self.equal_run(i, j, i == start, j == end);
            }
            i = j;
        }
    }

    fn equal_run(&mut self, start: usize, end: usize, leading: bool, trailing: bool) {
        let len = end - start;
        let c = self.context;
        if len > 2 * c {
            let head = if leading { 0 } else { c };
            let tail = if trailing { 0 } else { c };
            let hidden = start + head;
            let hidden_len = len - head - tail;
            if hidden_len > 0 && !self.expanded.contains(&hidden) {
                (start..hidden).for_each(|i| self.equal(i));
                self.rows.push(Row::Fold {
                    start: hidden,
                    len: hidden_len,
                });
                (hidden + hidden_len..end).for_each(|i| self.equal(i));
                return;
            }
        }
        (start..end).for_each(|i| self.equal(i));
    }

    fn change_block(&mut self, start: usize, end: usize) {
        match self.mode {
            DiffMode::Inline => self.rows.extend((start..end).map(Row::Line)),
            DiffMode::SideBySide => {
                let of = |kind| {
                    (start..end)
                        .filter(|i| self.lines.get(*i).is_some_and(|l| l.kind == kind))
                        .collect::<Vec<_>>()
                };
                let (old, new) = (of(DiffKind::Delete), of(DiffKind::Insert));
                for k in 0..old.len().max(new.len()) {
                    self.rows
                        .push(Row::Pair(old.get(k).copied(), new.get(k).copied()));
                }
            }
        }
    }
}
