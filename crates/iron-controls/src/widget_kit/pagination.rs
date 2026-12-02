//! Bounded pagination model for local or externally supplied collections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Pagination state: current page, page size and total item count.
pub struct Pagination {
    page: usize,
    page_size: usize,
    total: usize,
}
impl Pagination {
    /// A zero page size is normalized to one. Empty collections still have a
    /// display page (1/1), with an empty visible range and no next/previous action.
    pub fn new(page_size: usize, total: usize) -> Self {
        Self {
            page: 0,
            page_size: page_size.max(1),
            total,
        }
    }
    /// Zero-based index of the current page.
    pub fn page(&self) -> usize {
        self.page
    }
    /// Items per page (always at least 1).
    pub fn page_size(&self) -> usize {
        self.page_size
    }
    /// Total number of items in the collection.
    pub fn total_items(&self) -> usize {
        self.total
    }
    /// Number of pages (at least 1, even when empty).
    pub fn page_count(&self) -> usize {
        self.total.div_ceil(self.page_size).max(1)
    }
    /// Updates the total item count, keeping the page within the valid range.
    pub fn set_total(&mut self, total: usize) {
        self.total = total;
        self.page = self.page.min(self.page_count() - 1);
    }
    /// Moves to `page`, clamped to the last page; returns `true` if the page changed.
    pub fn set_page(&mut self, page: usize) -> bool {
        let next = page.min(self.page_count() - 1);
        let changed = next != self.page;
        self.page = next;
        changed
    }
    /// Advances one page; returns `true` if the page changed.
    pub fn next_page(&mut self) -> bool {
        self.set_page(self.page.saturating_add(1))
    }
    /// Goes back one page; returns `true` if the page changed.
    pub fn previous_page(&mut self) -> bool {
        self.set_page(self.page.saturating_sub(1))
    }
    /// Range of item indices visible on the current page.
    pub fn visible_range(&self) -> std::ops::Range<usize> {
        let start = self.page.saturating_mul(self.page_size).min(self.total);
        start..start.saturating_add(self.page_size).min(self.total)
    }
}
