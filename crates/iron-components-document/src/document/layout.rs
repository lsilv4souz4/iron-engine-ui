//! Geometry, layout cache and scrolling of `Md3DocumentEditor`.

use super::*;

impl Md3DocumentEditor {
    // ------------------------------------------------------------ geometry

    pub(super) fn text_view(&self, r: LayoutRect) -> LayoutRect {
        let top = r.y + self.find.height(&self.metrics.components().find_bar);
        LayoutRect::new(
            r.x + PAD,
            top + PAD * 0.5,
            (r.width - 2.0 * PAD - SCROLLBAR).max(1.0),
            (r.height - self.find.height(&self.metrics.components().find_bar) - PAD).max(1.0),
        )
    }

    pub(super) fn layout_width(&self, view: LayoutRect) -> f32 {
        if self.wrap {
            view.width
        } else {
            NOWRAP_WIDTH
        }
    }

    pub(super) fn estimate(&self, index: usize, width: f32) -> f64 {
        let Some(block) = self.model.block(index) else {
            return 0.0;
        };
        // Only the last cell of each table row has a height.
        if matches!(block.kind, BlockKind::TableCell { .. })
            && matches!(
                self.model.block(index + 1).map(|b| b.kind),
                Some(BlockKind::TableCell { column, .. }) if column > 0
            )
        {
            return 0.0;
        }
        let st = self.metrics.type_style(block_role(block.kind));
        let avg = st.size as f32 * 0.52;
        let chars = block.len().max(1) as f32;
        let rows = if width > 0.0 {
            (chars * avg / width).ceil().max(1.0)
        } else {
            1.0
        };
        let extra = if block.kind.is_preformatted() {
            16.0
        } else {
            0.0
        };
        f64::from(rows * st.line_height + extra + GAP)
    }

    pub(super) fn reset_cache(&self) {
        let width = self.cache.borrow().width;
        let n = self.model.len();
        let estimates: Vec<f64> = (0..n).map(|i| self.estimate(i, width)).collect();
        let mut c = self.cache.borrow_mut();
        c.layouts = vec![None; n];
        c.heights = HeightIndex::new(estimates);
        c.live = 0;
        c.edited = None;
        c.metrics = self.metrics;
        c.rtl = self.rtl;
    }

    pub(super) fn ensure_cache(&self, width: f32) {
        let stale = {
            let c = self.cache.borrow();
            (c.width - width).abs() > 0.5
                || c.metrics != self.metrics
                || c.rtl != self.rtl
                || c.layouts.len() != self.model.len()
        };
        if stale {
            self.cache.borrow_mut().width = width;
            self.reset_cache();
        }
    }

    /// Arrangement of a paragraph (computed on demand; corrects the height).
    pub(super) fn layout_of(&self, index: usize) -> Option<Rc<RichLayout>> {
        if let Some(Some(l)) = self.cache.borrow().layouts.get(index) {
            return Some(l.clone());
        }
        // Table cell: width of the column, row laid out side by side.
        if let Some(cell) = self.cell_at(index) {
            let width = self.cache.borrow().width;
            let layout = Rc::new(self.cell_layout(index, cell, width)?);
            {
                let mut c = self.cache.borrow_mut();
                if let Some(slot) = c.layouts.get_mut(index) {
                    *slot = Some(layout.clone());
                    c.live += 1;
                    c.laid_out += 1;
                }
            }
            self.settle_row(cell);
            return Some(layout);
        }
        let block = self.model.block(index)?.clone();
        let kind = block.kind;
        let width = self.cache.borrow().width;
        // After an edit, only the lines near it are built again.
        let before = {
            let mut c = self.cache.borrow_mut();
            match c.edited.take() {
                Some((i, layout)) if i == index => Some(layout),
                other => {
                    c.edited = other;
                    None
                }
            }
        };
        let rebuilt = before.and_then(|old| {
            let old = Rc::try_unwrap(old).unwrap_or_else(|shared| (*shared).clone());
            RichLayout::relayout_edited(old, &block, width, &self.metrics, self.rtl)
        });
        let mut layout = match rebuilt {
            Some((layout, _)) => layout,
            None => RichLayout::compute(
                &RichText {
                    blocks: vec![block],
                },
                width,
                &self.metrics,
                self.rtl,
            ),
        };
        // Resolved image above the caption (the alternative text).
        if let Some((_, h)) = self.image_size(index, width) {
            let dy = h + images::IMAGE_GAP;
            for line in &mut layout.lines {
                line.top += dy;
                line.baseline += dy;
            }
            if let Some(geom) = layout.blocks.first_mut() {
                geom.bottom += dy;
                geom.height += dy;
            }
            layout.height += dy;
        }
        // Header with the language above the background of the fenced code
        // (like the header in Md3Markdown).
        if matches!(kind, BlockKind::FencedCode(lang) if !lang.is_empty()) {
            let dy = crate::rich_text::paint::code_header_height(&self.metrics);
            for line in &mut layout.lines {
                line.top += dy;
                line.baseline += dy;
            }
            if let Some(geom) = layout.blocks.first_mut() {
                geom.top += dy;
                geom.bottom += dy;
            }
            layout.height += dy;
        }
        let layout = Rc::new(layout);
        let mut c = self.cache.borrow_mut();
        if let Some(slot) = c.layouts.get_mut(index) {
            *slot = Some(layout.clone());
            c.live += 1;
            c.laid_out += 1;
        }
        c.heights.set(index, f64::from(layout.height + GAP));
        Some(layout)
    }

    pub(super) fn evict_far(&self, first: usize, last: usize) {
        let mut c = self.cache.borrow_mut();
        if c.live <= MAX_LIVE_LAYOUTS {
            return;
        }
        let keep = first.saturating_sub(256)..last + 256;
        let mut live = 0;
        for (i, slot) in c.layouts.iter_mut().enumerate() {
            if slot.is_some() {
                if keep.contains(&i) {
                    live += 1;
                } else {
                    *slot = None;
                }
            }
        }
        c.live = live;
    }

    pub(super) fn top_of(&self, index: usize) -> f64 {
        self.cache.borrow().heights.prefix(index)
    }

    /// Horizontal offset of an RTL paragraph without line wrapping.
    pub(super) fn rtl_shift(&self, layout: &RichLayout, view: LayoutRect) -> f32 {
        if !self.wrap && layout.blocks.first().is_some_and(|g| g.rtl) {
            view.width - layout.width
        } else {
            0.0
        }
    }

    /// Caret in document coordinates: (x, y, height).
    pub(super) fn caret_geom(&self, pos: RichPos) -> Option<(f32, f64, f32)> {
        let layout = self.layout_of(pos.block)?;
        let (x, y, h) = layout.caret(RichPos::new(0, pos.offset)).or_else(|| {
            let indent = layout.blocks.first().map_or(0.0, |g| g.indent);
            layout
                .lines
                .first()
                .map(|l| (l.frags.first().map_or(indent, |f| f.x), l.top, 20.0))
        })?;
        let shift = self.rtl_shift(&layout, self.text_view(self.view.get()));
        Some((x + shift, self.top_of(pos.block) + f64::from(y), h))
    }

    /// Position under a point in document coordinates.
    pub(super) fn hit_doc(&self, x: f32, y: f64) -> RichPos {
        let y = y.clamp(0.0, (self.content_height() - 1.0).max(0.0));
        let (mut index, _) = self.cache.borrow().heights.find(y);
        // In a table row, the cell is the one in the column under `x`.
        if let Some(cell) = self.cell_at(index) {
            let col_w = Self::column_width(cell.table, self.cache.borrow().width);
            let column = (x.max(0.0) / col_w) as usize;
            index = (cell.row_start + column).min(cell.row_end - 1);
        }
        let Some(layout) = self.layout_of(index) else {
            return self.model.end();
        };
        let top = self.top_of(index);
        let local_y = ((y - top) as f32).min(layout.height - 1.0).max(0.0);
        let shift = self.rtl_shift(&layout, self.text_view(self.view.get()));
        let p = layout.hit_test(x - shift, local_y);
        self.model.clamp(RichPos::new(index, p.offset))
    }

    pub(super) fn hit_point(&self, r: LayoutRect, x: f32, y: f32) -> RichPos {
        let view = self.text_view(r);
        self.ensure_cache(self.layout_width(view));
        self.hit_doc(
            x - view.x + self.scroll_x,
            f64::from(y - view.y) + self.scroll_y,
        )
    }

    /// Scrolls the minimum so the caret becomes visible.
    pub(super) fn reveal_caret(&mut self) {
        let view = self.text_view(self.view.get());
        self.ensure_cache(self.layout_width(view));
        let Some((x, y, h)) = self.caret_geom(self.caret) else {
            return;
        };
        let vh = f64::from(view.height);
        if y < self.scroll_y {
            self.scroll_y = y;
        } else if y + f64::from(h) > self.scroll_y + vh {
            self.scroll_y = y + f64::from(h) - vh;
        }
        self.scroll_y = self.scroll_y.max(0.0);
        if !self.wrap {
            if x < self.scroll_x {
                self.scroll_x = (x - 24.0).max(0.0);
            } else if x > self.scroll_x + view.width - 8.0 {
                self.scroll_x = x - view.width + 32.0;
            }
        } else {
            self.scroll_x = 0.0;
        }
    }
}
