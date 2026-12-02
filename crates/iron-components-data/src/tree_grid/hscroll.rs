//! Horizontal scrolling of the tree grid (`HScroll`).

use super::*;

/// Treegrid horizontal scroll state: resolved widths,
/// offset shared with the mounted bands, and the column window.
#[derive(Debug, Clone)]
pub(super) struct HScroll {
    pub(super) offset: Rc<Cell<f32>>,
    pub(super) widths: Vec<f32>,
    pub(super) win: Range<usize>,
    pub(super) left: f32,
    pub(super) overscan: usize,
    /// Scroll at the last window change (half-column hysteresis).
    pub(super) win_scroll: f32,
}

impl HScroll {
    pub(super) fn new() -> Self {
        Self {
            offset: Rc::new(Cell::new(0.0)),
            widths: Vec::new(),
            win: 0..usize::MAX,
            left: 0.0,
            overscan: COLUMN_OVERSCAN,
            win_scroll: 0.0,
        }
    }

    pub(super) fn content_width(&self) -> f32 {
        self.widths.iter().sum()
    }

    pub(super) fn mounted(&self) -> Range<usize> {
        let n = self.widths.len();
        let first = self.win.start.min(n);
        first..self.win.end.min(n).max(first)
    }

    /// Window for scroll `scroll` and visible width `view`: (first,
    /// last exclusive, inset, visible).
    pub(super) fn window(&self, scroll: f32, view: f32) -> (Range<usize>, f32, Range<usize>) {
        let n = self.widths.len();
        if view <= 0.0 || n == 0 {
            return (0..n, 0.0, 0..n);
        }
        let mut x = 0.0;
        let mut starts = Vec::with_capacity(n + 1);
        let mut first = None;
        let mut last = 0;
        for (i, w) in self.widths.iter().enumerate() {
            starts.push(x);
            if first.is_none() && x + w > scroll {
                first = Some(i);
            }
            if x < scroll + view {
                last = i + 1;
            }
            x += w;
        }
        starts.push(x);
        let vfirst = first.unwrap_or(n - 1).min(n - 1);
        let vlast = last.max(vfirst + 1).min(n);
        let start = vfirst.saturating_sub(self.overscan);
        let end = (vlast + self.overscan).min(n);
        (
            start..end,
            starts.get(start).copied().unwrap_or(0.0),
            vfirst..vlast,
        )
    }
}
