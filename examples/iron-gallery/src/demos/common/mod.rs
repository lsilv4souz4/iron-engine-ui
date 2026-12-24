//! Helpers shared by the demo pages: page column and wrapping rows.
//!
//! Both come from the page template (`crate::template`), so every demo uses
//! the same spacing tokens; the template panel already pads the demo, so
//! the column has no padding of its own.

use crate::template::{column, wrap, GAP_PAGE};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::Axes;
use iron_engine_ui::widgets::Md3ScrollView;

/// Root column of a demo: [`GAP_PAGE`] between its sections and a 16 dp
/// inner padding (the look the demos had before the template).
pub fn page() -> FlexContainer {
    let mut col = column(GAP_PAGE);
    col.style = col.style.with_padding_all(GAP_PAGE);
    col
}

/// [`page`] for content that needs the whole width of a phone (a calendar's
/// seven 48 dp columns): there the panel's own margin is the only one at the
/// sides. From 616 dp on it is the same as [`page`].
pub fn page_to_the_sides() -> FlexContainer {
    let mut col = page();
    if let Ok(side) = CssValue::parse("clamp(0px, calc(100vw - 600px), 16px)") {
        col.style.padding_left = side.clone();
        col.style.padding_right = side;
    }
    col
}

/// Row that wraps its children, with the same `gap` between columns and
/// between wrapped lines. Cross-axis alignment stays the flex default
/// (stretch), as the hand-written rows had it.
pub fn wrap_row(gap: f32) -> FlexContainer {
    let mut row = wrap(gap);
    row.style.align_items = None;
    row
}

/// What keeps a fixed width: on a screen narrower than it, the reader slides it
/// sideways instead of losing its end.
pub fn wide(child: impl Widget + 'static) -> Md3ScrollView {
    Md3ScrollView::new(child).with_axes(Axes::Horizontal)
}

/// A cell no wider than its line, for a `child` of fixed width that narrows
/// with the screen (`max_width` of 100%) or slides by itself.
pub fn within_line(child: impl Widget + 'static) -> FlexContainer {
    let mut cell = FlexContainer::col();
    cell.style.max_width = CssValue::Percent(100.0);
    cell.with_child(child)
}

/// [`wide`] for a control with an outline: the scrollbar goes below its lower
/// border instead of over it.
pub fn wide_control(child: impl Widget + 'static) -> Md3ScrollView {
    const SCROLLBAR_ROOM: f32 = 8.0;
    let mut style = iron_engine_ui::css::flexbox::FlexDivStyle::col();
    style.padding_bottom = CssValue::Dp(SCROLLBAR_ROOM);
    wide(FlexContainer::new(style).with_child(child))
}

#[cfg(test)]
pub(crate) mod test_frame {
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::widgets::{Md3Button, Md3IconButton};
    use iron_engine_ui::{
        core::{
            interaction::{InteractionManager, WidgetHitBox},
            widget::RenderOutput,
        },
        layout::LayoutEngine,
    };

    /// Ids of every widget in `root`'s subtree (depth-first, `root` first)
    /// whose concrete type is `T`. Tests use this instead of child indices,
    /// so wrapping a demo in sections does not break them.
    pub(crate) fn ids_of<T: 'static>(root: &dyn Widget) -> Vec<WidgetId> {
        let mut out = Vec::new();
        visit(root, &mut |w| {
            if w.as_any().is::<T>() {
                out.push(w.id());
            }
        });
        out
    }

    /// Id of the first widget of type `T` (depth-first) matching `pred`.
    pub(crate) fn find_id<T: 'static>(
        root: &dyn Widget,
        pred: impl Fn(&T) -> bool,
    ) -> Option<WidgetId> {
        let mut found = None;
        visit(root, &mut |w| {
            if found.is_none() {
                if let Some(t) = w.as_any().downcast_ref::<T>() {
                    if pred(t) {
                        found = Some(w.id());
                    }
                }
            }
        });
        found
    }

    /// Id of the `Md3Button` whose label is `label`.
    pub(crate) fn button_id(root: &dyn Widget, label: &str) -> Option<WidgetId> {
        find_id::<Md3Button>(root, |b| b.label() == label)
            .or_else(|| find_id::<Md3IconButton>(root, |b| b.accessible_name == label))
    }

    /// Mutable access to the first widget of type `T` (depth-first).
    pub(crate) fn find_mut<T: 'static>(root: &mut dyn Widget) -> Option<&mut T> {
        if root.as_any().is::<T>() {
            return root.as_any_mut().downcast_mut::<T>();
        }
        for child in root.children_mut() {
            if let Some(t) = find_mut::<T>(child.as_mut()) {
                return Some(t);
            }
        }
        None
    }

    fn visit(w: &dyn Widget, f: &mut dyn FnMut(&dyn Widget)) {
        f(w);
        for child in w.children() {
            visit(child.as_ref(), f);
        }
    }

    #[derive(Default)]
    pub(crate) struct Frame {
        pub(crate) text: Vec<TextDrawCommand>,
        pub(crate) overlay_text: Vec<TextDrawCommand>,
        pub(crate) hits: Vec<WidgetHitBox>,
        pub(crate) boxes: LayoutBoxes,
    }
    impl Frame {
        pub(crate) fn draw(&mut self, root: &mut Box<dyn Widget>) {
            // These tests read what the page builds, shown or not (texts
            // below the fold): every widget draws.
            iron_engine_ui::core::widget::set_paint_culling(false);
            render_widget_tree(
                root,
                &mut LayoutEngine::new(),
                &CssContext::new(320.0, 600.0),
                &ThemeManager::default(),
                320.0,
                600.0,
                &mut RenderOutput::new(
                    &mut Vec::new(),
                    &mut self.text,
                    &mut Vec::new(),
                    &mut self.overlay_text,
                    &mut self.hits,
                    &mut self.boxes,
                ),
            );
        }
        pub(crate) fn click(
            &self,
            root: &mut Box<dyn Widget>,
            manager: &mut InteractionManager,
            point: LogicalPoint,
        ) {
            manager.on_pointer_down(point, 0, &self.hits, root, &self.boxes);
            manager.on_pointer_up(point, 0, &self.hits, root, &self.boxes);
        }
        pub(crate) fn click_id(
            &self,
            root: &mut Box<dyn Widget>,
            manager: &mut InteractionManager,
            id: WidgetId,
        ) {
            let r = self.boxes[&id];
            self.click(
                root,
                manager,
                LogicalPoint::new(r.x + 10.0, r.y + r.height * 0.5),
            );
        }
    }

    /// A window that runs a demo widget as the app does (retained
    /// layout and paint, reduced motion), for the retained-contract checks of
    /// the gallery's own widgets.
    pub(crate) struct RestHost {
        pub(crate) host: iron_engine_ui::window::WinitApp,
        now: std::time::Instant,
    }

    impl RestHost {
        pub(crate) fn new(root: impl Widget + 'static) -> Self {
            let mut host =
                iron_engine_ui::window::WinitApp::new("gallery widget", 480, 320).with_root(root);
            host.theme_manager_mut().set_reduced_motion(true);
            let mut this = Self {
                host,
                now: std::time::Instant::now(),
            };
            this.frames(30);
            this.settle();
            this
        }
        /// `count` frames of 16 ms.
        pub(crate) fn frames(&mut self, count: u32) {
            for _ in 0..count {
                self.now += std::time::Duration::from_millis(16);
                self.host.drain_pending_tasks();
                self.host.step_frame_with_now(self.now);
                assert!(self.host.build_main_scene(480, 320));
            }
        }
        /// One tick visit (the motion policy pushed by the first frame asks
        /// for it), then frames until the tree rests.
        pub(crate) fn settle(&mut self) {
            self.host.advance_animations(std::time::Duration::ZERO);
            self.frames(10);
        }
        /// A click at the center of `id` (it must be on screen).
        pub(crate) fn click(&mut self, id: Option<WidgetId>) {
            let r = id
                .and_then(|id| self.host.widget_rect(id))
                .unwrap_or_default();
            let at = LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
            self.host.pointer_moved(at);
            self.host.pointer_button(true, 0);
            self.host.pointer_button(false, 0);
        }
        /// The tree is clean and idle.
        pub(crate) fn at_rest(&self) -> bool {
            self.host
                .root_widget()
                .is_some_and(|r| r.layout_clean() && r.tick_idle())
        }
        /// At rest, ten frames are skipped whole.
        pub(crate) fn assert_rests(&mut self, what: &str) {
            self.frames(60);
            self.settle();
            assert!(self.at_rest(), "{what}: the tree never rests");
            let before = self.host.paint_stats();
            self.frames(10);
            let after = self.host.paint_stats().since(before);
            assert_eq!(after.frames_skipped, 10, "{what}: {after:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::core::widget::{render_widget_tree, RenderOutput};
    use iron_engine_ui::css::values::CssContext;
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::prelude::LayoutBoxes;

    /// Where `page_to_the_sides` puts its content in a window `width` dp wide.
    fn content(width: f32) -> (f32, f32) {
        let mut col = page_to_the_sides();
        col.style.width = CssValue::Percent(100.0);
        let mut child = FlexContainer::col();
        child.style.width = CssValue::Percent(100.0);
        child.style.height = CssValue::Dp(40.0);
        let id = child.id();
        col.add_child(child);
        let mut root: Box<dyn Widget> = Box::new(col);
        let mut boxes = LayoutBoxes::default();
        render_widget_tree(
            &mut root,
            &mut LayoutEngine::new(),
            &CssContext::new(width, 600.0),
            &ThemeManager::default(),
            width,
            600.0,
            &mut RenderOutput::new(
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut boxes,
            ),
        );
        boxes.get(&id).map_or((-1.0, -1.0), |r| (r.x, r.width))
    }

    #[test]
    fn a_page_to_the_sides_has_no_side_margin_of_its_own_on_a_phone() {
        assert_eq!(content(360.0), (0.0, 360.0));
        assert_eq!(content(411.0), (0.0, 411.0));
        assert_eq!(content(800.0), (16.0, 768.0));
        assert_eq!(content(1280.0), (16.0, 1248.0));
    }
}
