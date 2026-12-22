//! The layout boxes of a subtree that is painted somewhere else than
//! where it was laid out (through a transform, an animation, a reveal).
//!
//! Such a wrapper lays its content out untransformed, keeps those boxes, and
//! hands them back to the content moved with its own box. Two moments ask for
//! them, and they must not be mixed:
//!
//! - **during a frame** ([`SubtreeBoxes::update_content`]): the wrapper's box
//!   is where the frame's layout put it, read from the boxes of that frame;
//! - **for an event** ([`SubtreeBoxes::at_paint`]): events arrive after a
//!   paint, so the wrapper's box is where it was last painted.
//!
//! `Md3Transform` and `Md3Animated` each had a copy of this code, and both
//! copies used the rectangle of the last paint during the frame too: in a
//! frame where a scroll and a layout came together the content was placed one
//! scroll step behind. The rule now lives here, once, and the two
//! methods name the moment they are for.

use super::{Widget, WidgetId};
use crate::layout::engine::LayoutBoxes;
use crate::layout::engine::LayoutRect;
use std::collections::HashSet;

/// The boxes of a wrapper's content, as the layout collected them.
#[derive(Debug, Default)]
pub struct SubtreeBoxes {
    boxes: LayoutBoxes,
}

impl SubtreeBoxes {
    /// No boxes yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// In `prepare_layout`: keeps, from the boxes of the frame, those of
    /// `content` and of everything under it (layout children and the semantic
    /// children a widget hosts outside `children()`).
    pub fn collect(&mut self, content: &dyn Widget, frame: &LayoutBoxes) {
        fn walk(
            widget: &dyn Widget,
            frame: &LayoutBoxes,
            seen: &mut HashSet<WidgetId>,
            out: &mut LayoutBoxes,
        ) {
            if !seen.insert(widget.id()) {
                return;
            }
            if let Some(rect) = frame.get(&widget.id()) {
                out.insert(widget.id(), *rect);
            }
            for child in widget.children() {
                walk(child.as_ref(), frame, seen, out);
            }
            widget.visit_semantic_children(&mut |child| {
                walk(child, frame, seen, out);
                std::ops::ControlFlow::Continue(())
            });
        }
        self.boxes.clear();
        let mut seen = HashSet::new();
        walk(content, frame, &mut seen, &mut self.boxes);
    }

    /// The box the layout gave `id`, if it is in the subtree.
    pub fn get(&self, id: WidgetId) -> Option<LayoutRect> {
        self.boxes.get(&id).copied()
    }

    /// In `update_layout_boxes`: hands `content` its boxes, moved with the
    /// box of `owner` where it is in this frame. That place comes from
    /// `frame`, the boxes the caller collected for this frame; `painted` (the
    /// rectangle of the last paint) is used only when the frame has no box
    /// for `owner`, and an empty one leaves the boxes as laid out.
    pub fn update_content(
        &self,
        owner: WidgetId,
        frame: &LayoutBoxes,
        painted: LayoutRect,
        content: &mut dyn Widget,
    ) {
        let now = frame.get(&owner).copied().unwrap_or(painted);
        if now.is_empty() {
            content.update_layout_boxes(&self.boxes);
            return;
        }
        let moved = self
            .boxes
            .iter()
            .map(|(id, rect)| (*id, self.moved(owner, *rect, now)))
            .collect();
        content.update_layout_boxes(&moved);
    }

    /// For an event: the box of `target` with `owner` where it was last
    /// painted (`painted`); `fallback` when `target` is not in the subtree.
    pub fn at_paint(
        &self,
        owner: WidgetId,
        target: WidgetId,
        painted: LayoutRect,
        fallback: LayoutRect,
    ) -> LayoutRect {
        self.boxes
            .get(&target)
            .map_or(fallback, |rect| self.moved(owner, *rect, painted))
    }

    /// `rect` moved by how far the owner's box went from where the layout
    /// collected it to `now`.
    fn moved(&self, owner: WidgetId, rect: LayoutRect, now: LayoutRect) -> LayoutRect {
        let origin = self.boxes.get(&owner).copied().unwrap_or_default();
        LayoutRect::new(
            rect.x + now.x - origin.x,
            rect.y + now.y - origin.y,
            rect.width,
            rect.height,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::widget::FlexContainer;

    /// A content that keeps the boxes it was handed.
    #[derive(Debug)]
    struct Keeps {
        inner: FlexContainer,
        got: LayoutBoxes,
    }

    impl Widget for Keeps {
        fn id(&self) -> WidgetId {
            self.inner.id()
        }
        fn layout(
            &mut self,
            engine: &mut crate::layout::LayoutEngine,
            ctx: &crate::css::values::CssContext,
        ) -> crate::layout::NodeId {
            self.inner.laid_out(engine, ctx)
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::GpuPrimitiveInstance>,
        ) {
        }
        fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
            self.got = boxes.clone();
        }
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn content() -> Keeps {
        Keeps {
            inner: FlexContainer::col(),
            got: LayoutBoxes::default(),
        }
    }

    /// During a frame the owner's place comes from the frame's boxes, not
    /// from the last paint (a scroll moved the owner by 40 and the
    /// last paint was before it).
    #[test]
    fn during_a_frame_the_content_moves_with_the_frame_box_of_its_owner() {
        let mut content = content();
        let owner = content.id();
        let laid_out = LayoutRect::new(10.0, 100.0, 200.0, 50.0);
        let mut boxes = SubtreeBoxes::new();
        boxes.collect(&content, &LayoutBoxes::from_iter([(owner, laid_out)]));
        let scrolled = LayoutRect::new(10.0, 60.0, 200.0, 50.0);
        let last_paint = laid_out;
        boxes.update_content(
            owner,
            &LayoutBoxes::from_iter([(owner, scrolled)]),
            last_paint,
            &mut content,
        );
        assert_eq!(content.got.get(&owner), Some(&scrolled));
    }

    /// Without a box in the frame the last paint is the fallback, and an
    /// empty one leaves the boxes as laid out.
    #[test]
    fn the_last_paint_is_only_the_fallback() {
        let mut content = content();
        let owner = content.id();
        let laid_out = LayoutRect::new(10.0, 100.0, 200.0, 50.0);
        let mut boxes = SubtreeBoxes::new();
        boxes.collect(&content, &LayoutBoxes::from_iter([(owner, laid_out)]));
        let painted = LayoutRect::new(10.0, 70.0, 200.0, 50.0);
        boxes.update_content(owner, &LayoutBoxes::default(), painted, &mut content);
        assert_eq!(content.got.get(&owner), Some(&painted));
        boxes.update_content(
            owner,
            &LayoutBoxes::default(),
            LayoutRect::default(),
            &mut content,
        );
        assert_eq!(content.got.get(&owner), Some(&laid_out));
    }

    /// For an event the owner is where it was painted; a target outside the
    /// subtree keeps the rectangle the caller had.
    #[test]
    fn for_an_event_the_owner_is_where_it_was_painted() {
        let content = content();
        let owner = content.id();
        let laid_out = LayoutRect::new(0.0, 100.0, 200.0, 50.0);
        let mut boxes = SubtreeBoxes::new();
        boxes.collect(&content, &LayoutBoxes::from_iter([(owner, laid_out)]));
        let painted = LayoutRect::new(0.0, 20.0, 200.0, 50.0);
        let fallback = LayoutRect::new(1.0, 2.0, 3.0, 4.0);
        assert_eq!(boxes.at_paint(owner, owner, painted, fallback), painted);
        assert_eq!(
            boxes.at_paint(owner, WidgetId(u64::MAX), painted, fallback),
            fallback
        );
    }
}
