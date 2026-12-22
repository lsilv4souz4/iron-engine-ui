//! `Preview`: the swatch showing the initial color next to the current one.
//! Split out of `spectrum_picker.rs`; every public item keeps its
//! `crate::widgets::spectrum_picker` path.

use super::*;
use md3_design::shape::CornerSides;
use md3_design::tokens::CornerRole;

debug_part!(Preview);

pub(super) struct Preview {
    pub(super) id: WidgetId,
    pub(super) shared: Shared,
    pub(super) retained: Retained,
}

impl Widget for Preview {
    fn id(&self) -> WidgetId {
        self.id
    }
    iron_engine_core::retained_leaf!(retained);
    fn retains_paint(&self) -> bool {
        false
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let size = ctx.ui_metrics.components().spectrum.preview;
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(size))
            .with_height(CssValue::Dp(size));
        style.flex_shrink = 0.0;
        let key = iron_engine_core::layout::engine::layout_key(&"preview");
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let core = self.shared.borrow();
        let clip = clip.intersect(r);
        let half = r.width * 0.5;
        let left = LayoutRect::new(r.x, r.y, half, r.height);
        let right = LayoutRect::new(r.x + half, r.y, r.width - half, r.height);
        if core.show_alpha {
            checker(out, r, clip, theme);
        }
        let shapes = &theme.tokens().shape;
        let small = shapes.radius(CornerRole::Small, r.height);
        let mut old = shape(left, clip, small, core.original, Argb::TRANSPARENT, 0.0);
        old.corner_radii = shapes
            .radii(CornerRole::Small, CornerSides::Start, r.height)
            .to_array();
        out.push(old);
        let mut new = shape(right, clip, small, core.argb(), Argb::TRANSPARENT, 0.0);
        new.corner_radii = shapes
            .radii(CornerRole::Small, CornerSides::End, r.height)
            .to_array();
        out.push(new);
        out.push(shape(
            r,
            clip,
            8.0,
            Argb::TRANSPARENT,
            theme.scheme().outline_variant,
            1.0,
        ));
    }
}
