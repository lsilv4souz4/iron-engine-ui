//! Painting of the blocks of `Md3DocumentEditor`.
//!
//! Backgrounds, frames, span marks, markers, alert header
//! and text come from the same functions as `Md3RichText` (and therefore
//! `Md3Markdown`), in `rich_text/paint.rs`.

use super::*;
use crate::rich_text::paint::Painter;

impl Md3DocumentEditor {
    // ------------------------------------------------------------ painting

    /// Painter of paragraph `layout` with origin at (`ox`, `oy`).
    fn painter<'a>(
        layout: &RichLayout,
        ox: f32,
        oy: f32,
        width: f32,
        clip: LayoutRect,
        s: &'a md3_design::color::DynamicScheme,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> Painter<'a> {
        let (block_corner, inline_corner) = Painter::corners(theme);
        Painter {
            s,
            clip,
            ox,
            oy,
            width: layout.width,
            fill_width: width,
            code_header: true,
            block_corner,
            inline_corner,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_block(
        &self,
        index: usize,
        layout: &RichLayout,
        ox: f32,
        oy: f32,
        width: f32,
        clip: LayoutRect,
        s: &md3_design::color::DynamicScheme,
        theme: &iron_engine_core::core::theme::ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (Some(block), Some(geom)) = (self.model.block(index), layout.blocks.first()) else {
            return;
        };
        let painter = Self::painter(layout, ox, oy, width, clip, s, theme);
        if matches!(block.kind, BlockKind::TableCell { .. }) {
            // The table grid.
            self.paint_cell_frame(index, ox, oy, clip, s, out);
        } else {
            painter.block_decoration(block, geom, &self.metrics.components().rich_text, out);
        }
        painter.fragment_decorations(block, geom, &layout.lines, out);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_block_text(
        &self,
        index: usize,
        layout: &RichLayout,
        ox: f32,
        oy: f32,
        clip: [f32; 4],
        s: &md3_design::color::DynamicScheme,
        theme: &iron_engine_core::core::theme::ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (Some(block), Some(geom)) = (self.model.block(index), layout.blocks.first()) else {
            return;
        };
        let [x, y, w, h] = clip;
        let width = self.text_view(self.view.get()).width;
        let painter = Self::painter(layout, ox, oy, width, LayoutRect::new(x, y, w, h), s, theme);
        painter.block_text(block, geom, &layout.lines, self.strings, &self.metrics, out);
    }

    /// Visible paragraphs: (index, top on screen, arrangement).
    pub(super) fn visible_layouts(&self, view: LayoutRect) -> Vec<(usize, f32, Rc<RichLayout>)> {
        self.ensure_cache(self.layout_width(view));
        let (first, _) = self.cache.borrow().heights.find(self.scroll_y);
        let mut out = Vec::new();
        let mut i = first;
        let bottom = self.scroll_y + f64::from(view.height);
        while i < self.model.len() {
            let Some(layout) = self.layout_of(i) else {
                break;
            };
            let top = self.top_of(i);
            if top > bottom {
                break;
            }
            out.push((i, view.y + (top - self.scroll_y) as f32, layout));
            i += 1;
        }
        let last = out.last().map_or(first, |v| v.0 + 1);
        self.visible.set((first, last));
        self.evict_far(first, last);
        out
    }
}
