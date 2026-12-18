//! Independent layout of an embedded viewport using the same tree pipeline as native roots.
use crate::{
    core::{
        interaction::WidgetHitBox,
        metrics::UiMetrics,
        theme::ThemeManager,
        widget::{
            layout_widget_tree_in, render_widget_recursive, RaisedScope, RaisedStack, RenderOutput,
            TextDrawCommand, Widget, WidgetId,
        },
    },
    css::values::CssContext,
    layout::{LayoutEngine, LayoutRect},
    scene::GpuPrimitiveInstance,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
type PaintCache = (LayoutRect, LayoutRect, ThemeManager, Rc<SubtreePaint>);
#[derive(Debug, Default)]
pub struct SubtreeLayout {
    /// What the subtree inherits from the parent layout (metrics, locale,
    /// direction, glass); its viewport is the size passed to [`Self::layout`].
    inherited: CssContext,
    engine: LayoutEngine,
    node: Option<crate::layout::NodeId>,
    root: Option<WidgetId>,
    cache: RefCell<Option<PaintCache>>,
    /// Raised-paint buffers, kept between frames.
    raised: RefCell<RaisedStack>,
    /// The root fills the whole viewport (see [`Self::set_fill`]).
    fill: bool,
}
#[derive(Debug, Default)]
pub struct SubtreePaint {
    pub commands: Vec<crate::scene::PaintCommand>,
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub text: Vec<TextDrawCommand>,
}
impl SubtreeLayout {
    pub fn set_ui_metrics(&mut self, metrics: UiMetrics) {
        self.inherited.ui_metrics = metrics;
    }
    /// The subtree is laid out with the parent's metrics, locale, text
    /// direction and glass (only the viewport is its own). Without it the
    /// widgets inside a popover, sheet or dialog spoke pt-BR in an English app.
    pub fn set_context(&mut self, ctx: &CssContext) {
        self.inherited = *ctx;
    }
    /// Lays the root out as the only child of a viewport-sized slot,
    /// so a growing root fills it (a fullscreen child) instead of collapsing
    /// to its content height.
    pub fn set_fill(&mut self, fill: bool) {
        self.fill = fill;
    }
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.engine.reduced_motion = Some(reduced);
    }
    pub fn status(&self) -> crate::layout::engine::LayoutStabilization {
        self.engine.stabilization
    }
    pub fn layout(&mut self, root: &mut Box<dyn Widget>, width: f32, height: f32) {
        self.invalidate();
        // The environment (safe areas, keyboard) is the parent's, as the
        // rest of the inherited context.
        let node = layout_widget_tree_in(
            root,
            &mut self.engine,
            &self
                .inherited
                .with_viewport(width, height)
                .with_scale_factor(crate::css::values::frame_scale_factor()),
            width,
            height,
            self.fill,
        );
        self.node = self.engine.stabilization.converged.then_some(node);
        self.root = Some(root.id());
    }
    pub fn paint(
        &self,
        root: &dyn Widget,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        refresh: bool,
    ) -> Option<Rc<SubtreePaint>> {
        if self.root != Some(root.id()) {
            return None;
        }
        if !refresh {
            if let Some((r, c, t, frame)) = self.cache.borrow().as_ref() {
                if *r == rect && *c == clip && *t == *theme {
                    return Some(frame.clone());
                }
            }
        }
        let Some(node) = self.node else {
            return Some(Rc::new(SubtreePaint::default()));
        };
        let mut p = Vec::new();
        let mut text = Vec::new();
        let mut overlay = Vec::new();
        let mut ot = Vec::new();
        let mut commands = Vec::new();
        let mut overlays = Vec::new();
        let mut hits = Vec::new();
        let mut boxes = HashMap::new();
        let mut output = RenderOutput::new(
            &mut p,
            &mut text,
            &mut overlay,
            &mut ot,
            &mut hits,
            &mut boxes,
        );
        output.scene = Some(&mut commands);
        output.overlay_scene = Some(&mut overlays);
        let mut raised = self.raised.take();
        output.swap_raised(&mut raised);
        // The subtree is a stacking context of its own: its raised paint
        // stays in its frame, not in the walk that embeds it.
        {
            let mut window = RaisedScope::new(&mut output, true);
            render_widget_recursive(
                root,
                node,
                &self.engine,
                crate::layout::Point {
                    x: rect.x,
                    y: rect.y,
                },
                (clip.intersect(rect), clip.intersect(rect)),
                theme,
                &mut window,
                (None, false),
            );
        }
        output.swap_raised(&mut raised);
        self.raised.replace(raised);
        commands.extend(overlays);
        p.extend(overlay);
        text.extend(ot);
        let frame = Rc::new(SubtreePaint {
            commands,
            primitives: p,
            text,
        });
        if refresh {
            *self.cache.borrow_mut() = Some((rect, clip, theme.clone(), frame.clone()));
        }
        Some(frame)
    }
    pub fn invalidate(&self) {
        self.cache.borrow_mut().take();
    }
    pub fn collect(
        &self,
        root: &dyn Widget,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut HashMap<WidgetId, LayoutRect>,
    ) {
        if self.root != Some(root.id()) {
            return;
        }
        if let Some(node) = self.node {
            self.collect_node(
                root,
                node,
                crate::layout::Point {
                    x: rect.x,
                    y: rect.y,
                },
                clip.intersect(rect),
                clip.intersect(rect),
                hits,
                boxes,
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn collect_node(
        &self,
        w: &dyn Widget,
        node: crate::layout::NodeId,
        origin: crate::layout::Point,
        clip: LayoutRect,
        viewport: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut HashMap<WidgetId, LayoutRect>,
    ) {
        let r = self
            .engine
            .get_layout_rect(node, origin)
            .unwrap_or_default();
        let matrix = w.paint_transform(r);
        let existing = (matrix != crate::scene::Affine2::IDENTITY).then(|| {
            boxes
                .keys()
                .copied()
                .collect::<std::collections::HashSet<_>>()
        });
        let hit_start = hits.len();
        // The debug check of the overlay collect above this one knows
        // the widgets it walked (see `keyboard::FocusPartsCheck::finish`).
        #[cfg(debug_assertions)]
        crate::core::keyboard::note_collected_widget(w);
        boxes.insert(w.id(), r);
        if w.is_hit_testable() {
            hits.push(WidgetHitBox {
                geometry: None,
                id: w.id(),
                rect: r,
                clip,
                z_layer: w.z_layer(),
                is_focusable: w.is_focusable(),
            });
        }
        let (shift_x, shift_y) = w.child_paint_offset();
        for (child, node) in w
            .children()
            .iter()
            .zip(self.engine.layout_children(node).to_vec())
        {
            self.collect_node(
                child.as_ref(),
                node,
                crate::layout::Point {
                    x: r.x + shift_x,
                    y: r.y + shift_y,
                },
                if matrix != crate::scene::Affine2::IDENTITY {
                    r
                } else if w.clips_children() {
                    clip.intersect(r)
                } else {
                    clip
                },
                viewport,
                hits,
                boxes,
            );
        }
        let overlay = if w.overlay_uses_window_viewport() && !clip.intersect(r).is_empty() {
            viewport
        } else {
            clip
        };
        #[cfg(debug_assertions)]
        let (overlay_start, check) = (hits.len(), crate::core::keyboard::begin_focus_parts_check());
        w.collect_overlay_hit_boxes(r, overlay, hits, boxes);
        #[cfg(debug_assertions)]
        check.finish(w, hits.get(overlay_start..).unwrap_or_default());
        if let Some(existing) = existing {
            crate::core::widget::transform_geometry(
                matrix,
                clip,
                hits.get_mut(hit_start..).unwrap_or_default(),
                boxes,
                Some(&existing),
            );
        }
    }
}
