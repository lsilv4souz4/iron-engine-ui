//! Pagination, the mapping between visible rows and the rows the
//! body lists, range selection and the horizontal scrollbar thumb of
//! `Md3TreeGrid`.

use super::*;
use std::collections::HashSet;

/// Thickness of the horizontal scrollbar thumb, in dp.
const H_THUMB_DP: f32 = 4.0;
/// Shortest thumb, in dp.
const H_THUMB_MIN_DP: f32 = 24.0;

impl Md3TreeGrid {
    // ---------------------------------------------------------- pagination

    /// Pagination with `page_size` visible rows per page and the
    /// sizes offered by the paginator placed under the body. The flattened
    /// list keeps every visible row (`visible_len`, `cell_text` and the row
    /// indices do not change); the body mounts the current page only, and
    /// expanding or collapsing a node updates the total.
    pub fn with_pagination(
        mut self,
        page_size: usize,
        sizes: impl IntoIterator<Item = usize>,
    ) -> Self {
        self.paginated = Some((page_size.max(1), sizes.into_iter().collect()));
        let offset = self.body().map_or(0.0, VirtualList::scroll_offset);
        self.rebuild(offset);
        self.focus_body();
        self
    }

    /// The paginator (with pagination).
    pub fn paginator(&self) -> Option<&Md3Paginator> {
        self.content.get(2)?.as_any().downcast_ref()
    }

    /// The paginator, mutable (with pagination).
    pub fn paginator_mut(&mut self) -> Option<&mut Md3Paginator> {
        self.content.get_mut(2)?.as_any_mut().downcast_mut()
    }

    /// Visible rows the body shows now (all of them without pagination).
    pub fn page_range(&self) -> Range<usize> {
        let total = self.visible_len();
        self.cols
            .borrow()
            .page
            .clone()
            .map_or(0..total, |p| p.start.min(total)..p.end.min(total))
    }

    /// Goes to page `page` (clamped to the last one); the focus moves onto
    /// the page. Does nothing without pagination.
    pub fn set_page(&mut self, page: usize) {
        if let Some(p) = self.paginator_mut() {
            p.set_page(page);
        }
        self.apply_page(true);
    }

    /// The paginator for `rebuild` (the total is the current row count).
    pub(super) fn make_paginator(&self) -> Option<Md3Paginator> {
        let (size, sizes) = self.paginated.clone()?;
        let total = self.visible_len();
        let mut paginator =
            Md3Paginator::new(Pagination::new(size, total)).with_locale(self.cols.borrow().locale);
        if !sizes.is_empty() {
            paginator = paginator.with_page_sizes(sizes);
        }
        Some(paginator)
    }

    /// The rows changed: the paginator learns the total and the page is cut
    /// again (the focused row stays where it is).
    pub(super) fn sync_total(&mut self) {
        let total = self.visible_len();
        if let Some(p) = self.paginator_mut() {
            p.set_total(total);
        }
        self.apply_page(false);
    }

    /// The user turned the page in the paginator (it counts its changes).
    pub(super) fn sync_paginator(&mut self) {
        let changes = self.paginator().map_or(0, Md3Paginator::change_count);
        if changes == self.paginator_changes {
            return;
        }
        self.paginator_changes = changes;
        self.apply_page(true);
    }

    /// Cuts the page the paginator shows. With `to_page`, a focus outside
    /// it moves to the first row of the page and the body scrolls to the top.
    fn apply_page(&mut self, to_page: bool) {
        let range = self.paginator().map(|p| p.pagination().visible_range());
        let changed = {
            let mut cols = self.cols.borrow_mut();
            if cols.page == range {
                false
            } else {
                cols.page = range.clone();
                true
            }
        };
        if !changed {
            return;
        }
        if let (true, Some(range)) = (to_page, range) {
            let focus = self.shared.borrow().focus;
            if !range.contains(&focus) {
                self.shared.borrow_mut().focus = range.start;
            }
            if let Some(list) = self.body_mut() {
                list.scroll_to(0.0);
            }
        }
        self.invalidate_rows();
        self.ensure_ids();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    // ------------------------------------------------------ row <-> list

    /// Index in the body list of visible row `row`, if it is on the page.
    pub(super) fn row_to_list(&self, row: usize) -> Option<usize> {
        let cols = self.cols.borrow();
        match &cols.page {
            None => Some(row),
            Some(p) => p.contains(&row).then(|| row - p.start),
        }
    }

    /// Visible row of body list index `index`.
    pub(super) fn list_to_row(&self, index: usize) -> usize {
        self.cols.borrow().page_start() + index
    }

    /// Mounted rows, as visible row indices.
    pub(super) fn mounted_rows(&self) -> Range<usize> {
        let start = self.cols.borrow().page_start();
        let r = self.body().map_or(0..0, VirtualList::mounted_range);
        r.start + start..r.end + start
    }

    /// Shows the focused row in the body: turns the page to it when it is
    /// on another one, and scrolls it into view.
    pub(super) fn focus_body(&mut self) {
        let focus = self.shared.borrow().focus;
        if self.visible_len() == 0 {
            return;
        }
        if self.row_to_list(focus).is_none() {
            let size = self
                .paginator()
                .map_or(1, |p| p.pagination().page_size().max(1));
            if let Some(p) = self.paginator_mut() {
                p.set_page(focus / size);
            }
            let range = self.paginator().map(|p| p.pagination().visible_range());
            self.cols.borrow_mut().page = range;
            if let Some(list) = self.body_mut() {
                list.invalidate();
                list.scroll_to(0.0);
            }
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        if let Some(i) = self.row_to_list(focus) {
            if let Some(list) = self.body_mut() {
                list.focus_item(i);
            }
        }
    }

    /// Rectangle of visible row `row` on screen (`None` when it is on
    /// another page or there is no body yet).
    pub fn row_rect(&self, row: usize) -> Option<LayoutRect> {
        let i = self.row_to_list(row)?;
        Some(self.body()?.item_rect(i))
    }

    // ------------------------------------------------------------ selection

    /// Replaces the selection by the visible rows `from..=to` (in
    /// either order; disabled rows are skipped). Multi selection only.
    pub fn select_range(&mut self, from: usize, to: usize) {
        if self.shared.borrow().selection != TreeSelection::Multi {
            return;
        }
        let (a, b) = (from.min(to), from.max(to));
        let nodes: Vec<NodeId> = {
            let s = self.shared.borrow();
            s.rows
                .iter()
                .skip(a)
                .take(b - a + 1)
                .map(|r| r.id)
                .filter(|n| !s.provider.is_disabled(*n))
                .collect()
        };
        self.replace_selection(nodes);
    }

    /// Selects every visible row (Ctrl+A). Multi selection only.
    pub fn select_all(&mut self) {
        if self.shared.borrow().selection != TreeSelection::Multi {
            return;
        }
        let nodes: Vec<NodeId> = {
            let s = self.shared.borrow();
            s.rows
                .iter()
                .map(|r| r.id)
                .filter(|n| !s.provider.is_disabled(*n))
                .collect()
        };
        self.replace_selection(nodes);
    }

    /// Clears the selection (one callback per node that was selected).
    pub fn clear_selection(&mut self) {
        self.replace_selection(Vec::new());
    }

    /// Sets the selection to `nodes`, telling `on_select` what changed.
    fn replace_selection(&mut self, nodes: Vec<NodeId>) {
        let mut events = Vec::new();
        {
            let mut s = self.shared.borrow_mut();
            let next: HashSet<NodeId> = nodes.iter().copied().collect();
            for old in &s.selected {
                if !next.contains(old) {
                    events.push((*old, false));
                }
            }
            for n in &nodes {
                if !s.selected.contains(n) {
                    events.push((*n, true));
                }
            }
            if events.is_empty() {
                return;
            }
            s.selected = next;
        }
        if let Some(body) = self.body_mut() {
            body.mark_paint();
        }
        if let Some(cb) = self.on_select.clone() {
            for (node, on) in events {
                cb(node, on);
            }
        }
    }

    // ------------------------------------------------- horizontal thumb

    /// Thumb of the horizontal scrollbar, at the bottom of the body;
    /// `None` when the columns fit or there is no horizontal scrolling.
    pub fn horizontal_thumb(&self) -> Option<LayoutRect> {
        let (track, width, x) = self.h_track()?;
        Some(LayoutRect::new(
            track.x + x,
            track.y + track.height - H_THUMB_DP - 2.0,
            width,
            H_THUMB_DP,
        ))
    }

    /// (track = body viewport, thumb width, thumb offset in the track).
    fn h_track(&self) -> Option<(LayoutRect, f32, f32)> {
        let content = self.cols.borrow().h.as_ref()?.content_width();
        let track = self.body()?.viewport();
        let view = track.width;
        if view <= 0.0 || content <= view + 0.5 {
            return None;
        }
        let width = (view / content * view).max(H_THUMB_MIN_DP).min(view);
        let room = view - width;
        let x = if room > 0.0 {
            self.scroll_x() / (content - view) * room
        } else {
            0.0
        };
        Some((track, width, x))
    }

    /// Pointer on the thumb: a press starts the drag, moves scroll, the
    /// release ends it. `None` when the event is not for the thumb.
    pub(super) fn h_thumb_pointer(&mut self, event: &DomEvent) -> Option<EventResponse> {
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } => {
                let thumb = self.horizontal_thumb()?;
                if !thumb.inset(-4.0, -4.0).contains_point(x, y) {
                    return None;
                }
                self.h_drag = Some((x, self.scroll_x()));
                self.retained.mark(Dirty::PAINT);
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerMove { x, .. } => {
                let (x0, start) = self.h_drag?;
                let (track, width, _) = self.h_track()?;
                let content = self
                    .cols
                    .borrow()
                    .h
                    .as_ref()
                    .map_or(0.0, HScroll::content_width);
                let room = track.width - width;
                if room > 0.0 {
                    self.set_scroll_x(start + (x - x0) * (content - track.width) / room);
                }
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerUp { button: 0, .. } | DomEventKind::PointerCancel
                if self.h_drag.is_some() =>
            {
                self.h_drag = None;
                self.retained.mark(Dirty::PAINT);
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }

    /// Paints the horizontal thumb (`render_overlay`).
    pub(super) fn paint_h_thumb(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(thumb) = self.horizontal_thumb() else {
            return;
        };
        let sc = theme.scheme();
        let color = if self.h_drag.is_some() {
            sc.on_surface
        } else {
            sc.outline
        };
        let r = H_THUMB_DP * 0.5;
        out.push(GpuPrimitiveInstance {
            bounds: thumb.to_array(),
            clip_bounds: clip.intersect(thumb).to_array(),
            corner_radii: [r; 4],
            bg_color: color.to_linear_f32_rgba(),
            ..Default::default()
        });
    }
}
