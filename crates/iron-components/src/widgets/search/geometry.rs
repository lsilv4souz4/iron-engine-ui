//! Geometry of the bar, the list and the text of `Md3SearchBar`.

use super::*;

impl Md3SearchBar {
    pub(super) fn visible(&self) -> bool {
        self.expanded || self.reveal.value() > 0.0
    }

    pub(super) fn bar_height(&self) -> f32 {
        self.sizes().bar_height.max(
            self.metrics.type_style(TypeRole::BodyLarge).line_height
                + 2.0 * self.metrics.padding(16.0),
        )
    }

    pub(super) fn header_height(&self) -> f32 {
        match self.variant {
            SearchViewVariant::Docked => self.bar_height().max(self.sizes().docked_header_height),
            SearchViewVariant::FullScreen => self.sizes().full_screen_header_height,
        }
    }

    pub(super) fn list_total_height(&self) -> f32 {
        self.list
            .item_rects(LayoutRect::new(0.0, 0.0, 1.0, 0.0))
            .last()
            .map_or(0.0, |r| r.y + r.height)
    }

    /// Search view panel for the `anchor` bar in the `viewport` window.
    pub fn view_rect(&self, anchor: LayoutRect, viewport: LayoutRect) -> LayoutRect {
        match self.variant {
            SearchViewVariant::FullScreen => viewport,
            SearchViewVariant::Docked => {
                let header = self.header_height();
                let list = self.list_total_height();
                let body = if list > 0.0 {
                    1.0 + list.min(self.sizes().docked_max_height)
                } else {
                    0.0
                };
                let mut r = LayoutRect::new(anchor.x, anchor.y, anchor.width, header + body);
                let bottom = viewport.y + viewport.height;
                if r.y + r.height > bottom {
                    r.height = (bottom - r.y).max(header);
                }
                r
            }
        }
    }

    pub(super) fn header_rect(&self, view: LayoutRect) -> LayoutRect {
        LayoutRect::new(view.x, view.y, view.width, self.header_height())
    }

    /// Visible area of the suggestions list.
    pub fn list_area(&self, anchor: LayoutRect, viewport: LayoutRect) -> LayoutRect {
        let view = self.view_rect(anchor, viewport);
        let header = self.header_rect(view);
        let top = header.y + header.height + 1.0;
        LayoutRect::new(
            view.x,
            top,
            view.width,
            (view.y + view.height - top).max(0.0),
        )
    }

    pub(super) fn list_rect(&self, anchor: LayoutRect, viewport: LayoutRect) -> LayoutRect {
        let area = self.list_area(anchor, viewport);
        LayoutRect::new(
            area.x,
            area.y - self.scroll,
            area.width,
            self.list_total_height(),
        )
    }

    pub(super) fn max_scroll(&self, area: LayoutRect) -> f32 {
        (self.list_total_height() - area.height).max(0.0)
    }

    pub(super) fn touch(&self) -> f32 {
        self.metrics.components().touch_target
    }

    pub(super) fn leading_rect(&self, header: LayoutRect) -> LayoutRect {
        let pad = (self.header_height_min() - self.touch()) * 0.5;
        LayoutRect::new(
            header.x + pad.max(0.0),
            header.y + (header.height - self.touch()) * 0.5,
            self.touch(),
            self.touch(),
        )
    }

    pub(super) fn header_height_min(&self) -> f32 {
        self.sizes().bar_height
    }

    pub(super) fn trailing(&self, header: LayoutRect, expanded: bool) -> Vec<(Part, LayoutRect)> {
        let mut parts: Vec<Part> = (0..self.actions.len()).map(Part::Action).collect();
        if expanded && !self.edit.is_empty() {
            parts.push(Part::Clear);
        }
        let n = parts.len();
        let pad = ((self.header_height_min() - self.touch()) * 0.5).max(0.0);
        parts
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let x = header.x + header.width - pad - self.touch() * (n - i) as f32;
                (
                    p,
                    LayoutRect::new(
                        x,
                        header.y + (header.height - self.touch()) * 0.5,
                        self.touch(),
                        self.touch(),
                    ),
                )
            })
            .collect()
    }

    /// Text area between the leading icon and the trailing icons.
    pub fn text_rect(&self, header: LayoutRect, expanded: bool) -> LayoutRect {
        let x = header.x + self.sizes().padding + self.sizes().icon_size + self.sizes().padding;
        let right = self
            .trailing(header, expanded)
            .first()
            .map_or(header.x + header.width - self.sizes().padding, |(_, r)| r.x);
        LayoutRect::new(x, header.y, (right - x).max(0.0), header.height)
    }

    pub(super) fn line_layout(&self) -> SearchLayout {
        SearchLayout {
            style: self.metrics.type_style(TypeRole::BodyLarge),
        }
    }

    pub(super) fn x_of(&self, col: usize) -> f32 {
        self.line_layout()
            .caret(self.edit.line(0), col, CaretAffinity::Leading)
            .x
    }

    pub(super) fn caret_offset(&self) -> f32 {
        self.x_of(self.edit.cursor().col)
    }
}
