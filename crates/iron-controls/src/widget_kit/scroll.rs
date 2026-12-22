//! Viewport with clipped content and independent wheel scrolling (vertical,
//! and horizontal with `with_horizontal(true)`).
//!
//! the offsets, keys, wheel and scrollbars come from
//! [`ScrollController`]; scrolling is a paint shift (`child_paint_offset`).
//!
//! The browser's scrolling behavior applies to every scroll view:
//!
//! * **Overscroll** (on by default, every platform): wheel, trackpad, touch
//!   drag, flings and key jumps past an edge stretch the content with iOS's
//!   rubber band and spring back ([`Md3ScrollView::with_overscroll`]).
//!   Nested views scroll the inner one first, then the outer one; only when
//!   none can move does the innermost one stretch. Reduced motion: no stretch.
//! * **Scroll snap** ([`Md3ScrollView::with_snap`] and
//!   [`ScrollItem::with_snap_align`]), after flings, touch releases, wheel
//!   runs, keyboard lines and pages and programmatic scrolls.
//! * **Scrolling by code** ([`Md3ScrollView::scroll_to_with`],
//!   [`Md3ScrollView::scroll_into_view`], [`ScrollState`] requests), smooth
//!   or instant, also for keyboard focus ([`Md3ScrollView::with_focus_scroll`]).
//! * **Sticky children** ([`ScrollItem::with_sticky`]): pinned to an edge of
//!   the viewport while their parent is visible, pushed out by the end of
//!   the parent or by the next sticky sibling on the same edge. Done at
//!   paint and hit-test time (a paint shift), never by relayout.
//! * **Styleable scrollbar** ([`Md3ScrollView::with_scrollbar`]): thickness,
//!   colors (thumb, hover, drag, track), radius, overlay or classic,
//!   auto-hide; the thumb can be dragged and a drawn track pages.
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::scroll_controller::{
    chain_wheel, paint_scrollbars, ScrollRequest, ScrollWake, ScrollbarInteraction, WheelClaim,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_core::css::{
    flexbox::FlexDivStyle,
    values::{CssContext, CssValue},
};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::motion::MotionScheme;
use std::cell::Cell;
use std::rc::Rc;

/// Moved to `iron_engine_core::core::scroll_controller`; kept here for
/// compatibility.
pub use iron_engine_core::core::scroll_controller::ScrollState;
/// The scrolling vocabulary, re-exported for scroll view users.
pub use iron_engine_core::core::scroll_controller::{
    OverscrollEffect, ScrollAlign, ScrollAxis, ScrollBehavior, ScrollController, ScrollEdgeEffect,
    ScrollEdgeStyle, ScrollbarMode, ScrollbarStyle, SnapAlign, SnapAxis, SnapList, SnapStrictness,
    SnapType,
};

/// The axes a [`Md3ScrollView`] scrolls on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Axes {
    /// Vertical only (the default).
    #[default]
    Vertical,
    /// Horizontal only: the plain wheel, Home/End and the pages scroll sideways.
    Horizontal,
    /// Both axes; Shift+wheel scrolls sideways.
    Both,
}

/// The viewport edge a sticky [`ScrollItem`] pins to (CSS `top`,
/// `bottom`, `inset-inline-start`, `inset-inline-end` with
/// `position: sticky`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StickyEdge {
    /// The top edge (the default: section headers).
    #[default]
    Top,
    /// The bottom edge (footers, totals).
    Bottom,
    /// The start edge: left in left-to-right text, right in right-to-left.
    Start,
    /// The end edge: right in left-to-right text, left in right-to-left.
    End,
}

/// A child of a scroll view's content that snaps
/// ([`with_snap_align`](Self::with_snap_align)) or sticks to an edge
/// ([`with_sticky`](Self::with_sticky)), like CSS `scroll-snap-align` and
/// `position: sticky`. Anywhere inside an [`Md3ScrollView`] (not inside a
/// nested one, which owns its own items). It adds one plain layout node and
/// nothing to the accessibility tree: reading order stays the tree order.
///
/// A sticky item stays within its parent (its "section", the CSS containing
/// block) and is pushed out by the next sticky sibling on the same edge, so
/// a flat column of `[header, rows…, header, rows…]` works like grouped
/// sections.
#[derive(Debug)]
pub struct ScrollItem {
    id: WidgetId,
    child: Vec<Box<dyn Widget>>,
    style: FlexDivStyle,
    retained: iron_engine_core::core::dirty::RetainedContainer,
    snap: Option<SnapAlign>,
    sticky: Option<StickyEdge>,
    inset: f32,
    shift: Rc<Cell<(f32, f32)>>,
    /// Boxes of the child subtree relative to this item's unshifted
    /// box, so a stuck item can be repainted above the rows wherever
    /// the current scroll offset and shift put it (scrolling is a paint
    /// shift: no new layout, no new boxes).
    boxes: Vec<(WidgetId, LayoutRect)>,
}

impl ScrollItem {
    /// Wraps `child`; by itself it neither snaps nor sticks.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(child: impl Widget + 'static) -> Self {
        Self {
            id: WidgetId::next(),
            child: vec![Box::new(child)],
            style: FlexDivStyle::col(),
            retained: iron_engine_core::core::dirty::RetainedContainer::new(),
            snap: None,
            sticky: None,
            inset: 0.0,
            shift: Rc::new(Cell::new((0.0, 0.0))),
            boxes: Vec::new(),
        }
    }

    /// A stuck item (shift not zero) is drawn again as raised paint of
    /// its scroll view ([`Widget::render_raised`]), after every row, so it
    /// covers the content it slid over, under the view's scrollbar, and
    /// below whatever is painted after the view. Returns the origin of the
    /// recorded boxes for an item painted at `rect`.
    fn raised_origin(&self, rect: LayoutRect) -> Option<(f32, f32)> {
        self.sticky?;
        let now = self.shift.get();
        if now == (0.0, 0.0) {
            return None;
        }
        Some((rect.x + now.0, rect.y + now.1))
    }

    /// Visits the child subtree depth-first with the rect of each widget,
    /// for the raised repaint; a nested scroll view is left alone and a
    /// subtree outside `clip` (a header pushed out of view) is skipped.
    fn visit_subtree(
        &self,
        delta: (f32, f32),
        clip: LayoutRect,
        visit: &mut dyn FnMut(&dyn Widget, LayoutRect),
    ) {
        // The boxes were recorded in this same depth-first order, so
        // each lookup starts where the last match was (one pass, not a
        // linear search per widget; skipped subtrees are stepped over).
        fn walk(
            widget: &dyn Widget,
            boxes: &[(WidgetId, LayoutRect)],
            cursor: &mut usize,
            delta: (f32, f32),
            clip: LayoutRect,
            visit: &mut dyn FnMut(&dyn Widget, LayoutRect),
        ) {
            if widget.as_any().is::<Md3ScrollView>() {
                return;
            }
            let id = widget.id();
            let found = boxes
                .get(*cursor..)
                .and_then(|rest| rest.iter().position(|(b, _)| *b == id))
                .map(|at| *cursor + at)
                .or_else(|| boxes.iter().position(|(b, _)| *b == id));
            if let Some((at, (_, r))) = found.and_then(|at| Some((at, boxes.get(at)?))) {
                *cursor = at + 1;
                let rect = LayoutRect::new(r.x + delta.0, r.y + delta.1, r.width, r.height);
                if rect.intersect(clip).is_empty() {
                    return;
                }
                visit(widget, rect);
            }
            for child in widget.children() {
                walk(child.as_ref(), boxes, cursor, delta, clip, visit);
            }
        }
        let mut cursor = 0;
        for child in &self.child {
            walk(child.as_ref(), &self.boxes, &mut cursor, delta, clip, visit);
        }
    }

    fn collect_boxes(
        widget: &dyn Widget,
        boxes: &LayoutBoxes,
        out: &mut Vec<(WidgetId, LayoutRect)>,
    ) {
        if let Some(r) = boxes.get(&widget.id()) {
            out.push((widget.id(), *r));
        }
        for child in widget.children() {
            Self::collect_boxes(child.as_ref(), boxes, out);
        }
    }
    with_id_builder!();
    /// A snap point: `align` of this item lines up with the same edge of
    /// the viewport (used when the scroll view has a [`SnapType`]).
    pub fn with_snap_align(mut self, align: SnapAlign) -> Self {
        self.snap = Some(align);
        self
    }
    /// Pins the item to `edge` of the viewport while its parent is visible.
    pub fn with_sticky(mut self, edge: StickyEdge) -> Self {
        self.sticky = Some(edge);
        self
    }
    /// Distance in dp kept from the sticky edge (CSS `top: 8px`).
    pub fn with_sticky_inset(mut self, inset: f32) -> Self {
        self.inset = if inset.is_finite() { inset } else { 0.0 };
        self
    }
    /// Current sticky shift (dp) applied to the child; (0, 0) while it sits
    /// at its own place.
    pub fn sticky_shift(&self) -> (f32, f32) {
        self.shift.get()
    }
}

impl Widget for ScrollItem {
    iron_engine_core::retained_container!(retained, child);

    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        use iron_engine_core::core::dirty::RetainedContainer;
        let key = RetainedContainer::children_key(&self.child);
        if self.retained.clean(&self.child) {
            if let Some(node) = self.retained.recall(engine, ctx, &self.style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child = match self.child.first_mut() {
            Some(c) => c.laid_out(engine, ctx),
            None => engine.fallback_leaf_node(),
        };
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &[child]);
        self.retained
            .record(engine, start, node, ctx, &self.style, key)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.child
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.child
    }
    fn child_paint_offset(&self) -> (f32, f32) {
        self.shift.get()
    }
    /// A sticky item keeps the boxes of its child.
    fn ignores_position(&self) -> bool {
        self.sticky.is_none() && self.retained.ignores_position(&self.child)
    }
    /// A stuck child is drawn outside the item's own box (within its parent).
    fn clips_children(&self) -> bool {
        false
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        for child in &mut self.child {
            iron_engine_core::core::widget::place_child(child.as_mut(), boxes);
        }
        if self.sticky.is_some() {
            self.boxes.clear();
            for child in &self.child {
                Self::collect_boxes(child.as_ref(), boxes, &mut self.boxes);
            }
            // Children's boxes carry the shift of this layout; the item's own does not.
            if let Some(item) = boxes.get(&self.id).copied() {
                let shift = self.shift.get();
                for (_, r) in &mut self.boxes {
                    r.x -= item.x + shift.0;
                    r.y -= item.y + shift.1;
                }
            } else {
                self.boxes.clear();
            }
        }
    }
    /// While stuck, the header overlaps the rows of its own scroll view.
    /// The flat paint path draws every primitive of the page, then every
    /// text, so the rows' text would show through it: the ordered path
    /// draws it right.
    fn requires_ordered_paint(&self) -> bool {
        self.sticky.is_some() && self.shift.get() != (0.0, 0.0)
            || self.child.iter().any(|c| c.requires_ordered_paint())
    }
    /// While stuck, the subtree is painted again above the content
    /// (see `raised_origin`). Transforms and effects of the subtree
    /// are not replayed here: a sticky header is plain content.
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(origin) = self.raised_origin(rect) else {
            return;
        };
        self.visit_subtree(origin, clip, &mut |widget, rect| {
            widget.render(rect, clip, theme, out);
        });
    }
    fn render_raised_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let Some(origin) = self.raised_origin(rect) else {
            return;
        };
        self.visit_subtree(origin, clip, &mut |widget, rect| {
            widget.render_text(rect, clip, theme, out);
        });
    }
}

/// A sticky item resolved against the viewport: axis, direction and the
/// range its start may move in, in content coordinates.
#[derive(Debug)]
struct Sticky {
    shift: Rc<Cell<(f32, f32)>>,
    vertical: bool,
    /// Pins to the far edge (bottom or right).
    far: bool,
    inset: f32,
    start: f32,
    len: f32,
    /// Lowest and highest start allowed (parent and neighbor stickies).
    lo: f32,
    hi: f32,
}

/// Edge, inset and shift cell of a sticky item.
type StickyMark = (StickyEdge, f32, Rc<Cell<(f32, f32)>>);

/// An item found in the content, before sticky neighbors are known.
struct Found {
    parent: WidgetId,
    rect: LayoutRect,
    parent_rect: LayoutRect,
    snap: Option<SnapAlign>,
    sticky: Option<StickyMark>,
}

/// Viewport with clipped content and independent scrolling per axis.
pub struct Md3ScrollView {
    id: WidgetId,
    scroll: ScrollController,
    /// Layout style of the view's container.
    pub style: FlexDivStyle,
    content: Vec<Box<dyn Widget>>,
    bounds: LayoutRect,
    reveal: Option<WidgetId>,
    /// A `scroll_into_view` waiting for the target's box.
    pending: Option<ScrollRequest>,
    snaps: SnapList,
    stickies: Vec<Sticky>,
    scrollbar: ScrollbarStyle,
    edges: Option<ScrollEdgeEffect>,
    /// The edge band the theme asks for, dp.
    theme_edges: f32,
    bar: ScrollbarInteraction,
    focus_behavior: ScrollBehavior,
    wake: Option<ScrollWake>,
    /// The theme's motion scheme, read while painting.
    scheme: Cell<MotionScheme>,
    rtl: bool,
    /// The name of the view's accessibility node (`with_label`), and
    /// the strings of the last layout for the default name.
    label: Option<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    strings: &'static iron_engine_core::locale::UiStrings,
    /// The retained contract. The view is laid out again only when
    /// its content or its own effective style changed, and it marks its
    /// paint whenever what it shows moves (offset, stretch, scrollbar): see
    /// `after_scroll` and the event handlers.
    retained: iron_engine_core::core::dirty::RetainedContainer,
    /// The marks of `after_scroll`, which leave the content alone, and the
    /// layouts of the content seen by `layout` (counted when the content was
    /// not clean, or the context or engine changed: the boxes inside it may
    /// have moved in content space).
    marks: iron_engine_core::core::dirty::ScrollMarks,
    last_layout: Option<(u64, CssContext)>,
    /// What the snap points and sticky ranges were collected from.
    /// They are in content space, so a pass that only moved the offset
    /// (scrolling marks the layout for the box hand-off) keeps them.
    items_from: Option<ItemsKey>,
    /// Times `collect_items` ran (tests).
    #[cfg(test)]
    collections: u32,
}

/// Inputs of [`Md3ScrollView::collect_items`] other than the offset.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ItemsKey {
    content_layouts: u64,
    viewport: (f32, f32),
    content: (f32, f32),
    rtl: bool,
    axes: (bool, bool),
}

impl std::fmt::Debug for Md3ScrollView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ScrollView")
            .field("id", &self.id)
            .field("scroll", &self.scroll)
            .field("bounds", &self.bounds)
            .field("stickies", &self.stickies.len())
            .finish_non_exhaustive()
    }
}

impl Md3ScrollView {
    /// Vertical offset in dp.
    pub fn scroll_offset(&self) -> f32 {
        self.scroll.offset_y()
    }
    /// Horizontal offset in dp (0 unless `with_horizontal(true)`).
    pub fn scroll_offset_x(&self) -> f32 {
        self.scroll.offset_x()
    }
    /// The controller (offsets, extents, thumbs).
    pub fn controller(&self) -> &ScrollController {
        &self.scroll
    }
    /// Scrolls to vertical offset `offset`, keeping the current horizontal offset.
    pub fn scroll_to(&mut self, offset: f32) {
        let x = self.scroll.offset_x();
        self.scroll.scroll_to(x, offset);
        self.after_scroll();
    }
    /// Scrolls both axes (the horizontal one only with `with_horizontal(true)`).
    pub fn scroll_to_xy(&mut self, x: f32, y: f32) {
        self.scroll.scroll_to(x, y);
        self.after_scroll();
    }
    /// CSSOM `scrollTo({left, top, behavior})`: smooth uses the
    /// theme's motion scheme and is instant with reduced motion; with
    /// mandatory snapping the view ends on the nearest snap point.
    pub fn scroll_to_with(&mut self, x: f32, y: f32, behavior: ScrollBehavior) {
        self.sync_motion();
        let animating = self.scroll.is_animating();
        self.scroll.scroll_to_with(x, y, behavior, &self.snaps);
        self.after_scroll();
        self.wake_if_started(animating);
    }
    /// CSSOM `scrollIntoView`: brings the descendant `target` into
    /// view at the next layout (when its box is known).
    pub fn scroll_into_view(
        &mut self,
        target: WidgetId,
        inline: ScrollAlign,
        block: ScrollAlign,
        behavior: ScrollBehavior,
    ) {
        self.pending = Some(ScrollRequest::IntoView {
            target,
            inline,
            block,
            behavior,
        });
        // Resolved in `prepare_layout`, which runs only on a layout pass.
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
    }
    with_id_builder!();
    /// Restores and records the offset through `state`. The restored value is
    /// clamped against the content on the next layout.
    pub fn with_state(mut self, state: ScrollState) -> Self {
        // A request made through the state marks this view.
        state.attach_view(self.retained.handle());
        self.scroll = std::mem::take(&mut self.scroll).with_state(state);
        self
    }
    /// Also scrolls sideways. The content keeps its natural width (at
    /// least the viewport's); Shift+wheel, horizontal wheel deltas and
    /// Left/Right scroll it.
    ///
    /// Same as `with_axes(Axes::Both)` (`true`) or
    /// `with_axes(Axes::Vertical)` (`false`).
    pub fn with_horizontal(self, enabled: bool) -> Self {
        self.with_axes(if enabled { Axes::Both } else { Axes::Vertical })
    }
    /// The axes this view scrolls on (see [`Axes`]).
    pub fn with_axes(mut self, axes: Axes) -> Self {
        let enabled = axes != Axes::Vertical;
        self.scroll = std::mem::take(&mut self.scroll).with_vertical(axes != Axes::Horizontal);
        self.scroll.set_horizontal(enabled);
        if enabled {
            // A row lets the content keep its max-content width (a column would
            // fit it to the viewport).
            self.style.direction = iron_engine_core::layout::FlexDirection::Row;
            if self.style.width == CssValue::Auto {
                self.style.width = CssValue::Percent(100.0);
            }
            self.style.align_items = Some(iron_engine_core::layout::AlignItems::FlexStart);
            if let Some(content) = self
                .content
                .first_mut()
                .and_then(|c| c.as_any_mut().downcast_mut::<FlexContainer>())
            {
                content.style.width = CssValue::Auto;
                content.style.min_width = CssValue::Percent(100.0);
                content.mark_dirty(iron_engine_core::core::dirty::Dirty::LAYOUT);
            }
        }
        self
    }
    /// What happens at the edges. [`OverscrollEffect::Spring`] (the
    /// default) stretches and springs back like iOS on every platform;
    /// [`OverscrollEffect::None`] stops dead (CSS `overscroll-behavior:
    /// none`).
    pub fn with_overscroll(mut self, effect: OverscrollEffect) -> Self {
        self.scroll.set_overscroll(effect);
        self
    }
    /// CSS `scroll-snap-type`. The snap points are the
    /// [`ScrollItem`]s with a [`SnapAlign`] inside the content.
    pub fn with_snap(mut self, snap: SnapType) -> Self {
        self.scroll.set_snap_type(snap);
        self
    }
    /// The scrollbar's look and behavior; the default keeps the
    /// 4 dp overlay thumb in `outline`.
    pub fn with_scrollbar(mut self, style: ScrollbarStyle) -> Self {
        self.scrollbar = style;
        self
    }
    /// Blurs and fades the content as it goes under an edge, where a bar
    /// lies over it. Give it the height of the bar.
    pub fn with_edge_effect(mut self, effect: ScrollEdgeEffect) -> Self {
        self.edges = Some(effect);
        self
    }
    fn edge_effect(&self) -> Option<ScrollEdgeEffect> {
        ScrollEdgeEffect::resolve(self.edges, self.theme_edges)
    }
    /// How a keyboard focus move scrolls a hidden child into view
    /// (instant by default, like browsers).
    pub fn with_focus_scroll(mut self, behavior: ScrollBehavior) -> Self {
        self.focus_behavior = behavior;
        self
    }
    /// Names the view for assistive technology (default: the
    /// locale's "scroll area"). The name is read only when the view is
    /// focusable, that is, when its content overflows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(
        mut self,
        label: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                iron_engine_core::core::dirty::Dirty::PAINT,
            )
        });
        self
    }
    /// Creates a scroll view wrapping `child`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(child: impl Widget + 'static) -> Self {
        let mut content = FlexContainer::col().with_child(child);
        content.style.flex_shrink = 0.0;
        content.style.width = CssValue::Percent(100.0);
        Self {
            id: WidgetId::next(),
            scroll: ScrollController::new().with_overscroll(OverscrollEffect::Spring),
            style: FlexDivStyle::col().with_height(CssValue::Percent(100.0)),
            content: vec![Box::new(content)],
            bounds: LayoutRect::default(),
            reveal: None,
            pending: None,
            snaps: SnapList::new(),
            stickies: Vec::new(),
            scrollbar: ScrollbarStyle::default(),
            edges: None,
            theme_edges: 0.0,
            bar: ScrollbarInteraction::default(),
            focus_behavior: ScrollBehavior::Instant,
            wake: None,
            scheme: Cell::new(MotionScheme::Standard),
            rtl: false,
            label: None,
            label_bind: None,
            strings: iron_engine_core::locale::UiStrings::of(
                iron_engine_core::locale::Locale::PtBr,
            ),
            retained: iron_engine_core::core::dirty::RetainedContainer::new(),
            marks: iron_engine_core::core::dirty::ScrollMarks::new(),
            last_layout: None,
            items_from: None,
            #[cfg(test)]
            collections: 0,
        }
    }

    /// Snap points and stickies only change with a real layout of
    /// the content or a change of the viewport or content size.
    fn items_key(&self) -> ItemsKey {
        ItemsKey {
            content_layouts: self.marks.content_layout(),
            viewport: self.scroll.viewport(),
            content: self.scroll.content(),
            rtl: self.rtl,
            axes: (self.scroll.vertical(), self.scroll.horizontal()),
        }
    }

    /// Gutters (vertical bar width, horizontal bar height) reserved by a
    /// classic scrollbar.
    fn gutters(&self) -> (f32, f32) {
        let g = self.scrollbar.gutter();
        (
            if self.scroll.vertical() { g } else { 0.0 },
            if self.scroll.horizontal() { g } else { 0.0 },
        )
    }

    fn measure(&mut self, boxes: &LayoutBoxes) -> bool {
        self.bounds = boxes.get(&self.id).copied().unwrap_or_default();
        let content = self
            .content
            .first()
            .and_then(|c| boxes.get(&c.id()))
            .copied()
            .unwrap_or_default();
        let (gv, gh) = self.gutters();
        let animating = self.scroll.is_animating();
        // A cover on the foot (a standard sheet partly open) adds its height
        // to the scrollable room, so the last controls can rise above it; the
        // content size the state reports stays the content's.
        self.scroll.set_end_inset(self.covered_foot());
        let moved = self.scroll.set_extents(
            (self.bounds.width - gv, self.bounds.height - gh),
            (content.width, content.height),
        );
        if let Some(request) = self.scroll.take_into_view() {
            self.pending = Some(request);
        }
        self.wake_if_started(animating);
        if moved {
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::PAINT);
        }
        moved
    }

    /// Height of this view's foot covered by something painted on top
    /// ([`with_obscured_from`](iron_engine_core::core::widget::with_obscured_from)).
    fn covered_foot(&self) -> f32 {
        iron_engine_core::core::widget::obscured_from().map_or(0.0, |line| {
            let bottom = self.bounds.y + self.bounds.height;
            (bottom - line.max(self.bounds.y)).clamp(0.0, self.bounds.height)
        })
    }

    fn sync_motion(&mut self) {
        self.scroll.set_motion_scheme(self.scheme.get());
    }

    /// Wakes the host when an animation started outside an event or a tick
    /// (a layout-time request), so its first frame runs.
    fn wake_if_started(&self, was_animating: bool) {
        if !was_animating && self.scroll.is_animating() {
            // And the scheduler visits the view, so its `tick` runs
            // the animation. Nothing else marks it: a layout no longer marks
            // the content wholly dirty on every pass (see `layout`).
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::TICK);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }

    /// The offset or stretch changed: stickies follow, the scrollbar shows,
    /// and the view is marked (every change of what the view shows
    /// goes through here, so a retained frame never skips it). The layout is
    /// marked too: the offset moves every box below the view, and widgets that
    /// place their content by those boxes (a grid's header, a transform) get
    /// them on the layout pass, before they paint. That pass reuses the nodes
    /// of the clean content, so it costs the box hand-off, not a layout.
    fn after_scroll(&mut self) {
        self.update_stickies();
        self.bar.show(&self.scrollbar, self.wake.as_ref());
        self.marks.mark(
            self.retained.flags(),
            iron_engine_core::core::dirty::Dirty::LAYOUT
                | iron_engine_core::core::dirty::Dirty::PAINT,
        );
    }

    fn owns(&self, target: WidgetId) -> bool {
        iron_engine_core::core::widget::subtree_owns(self.id, &self.content, target)
    }

    /// Content coordinates of a layout box (boxes carry the paint shift).
    fn to_content(&self, r: LayoutRect, visual: (f32, f32)) -> LayoutRect {
        LayoutRect::new(
            r.x - self.bounds.x + visual.0,
            r.y - self.bounds.y + visual.1,
            r.width,
            r.height,
        )
    }

    /// Finds the [`ScrollItem`]s of the content: snap points and stickies.
    fn collect_items(&mut self, boxes: &LayoutBoxes, visual: (f32, f32)) {
        fn walk(parent: &dyn Widget, boxes: &LayoutBoxes, out: &mut Vec<Found>) {
            for child in parent.children() {
                if child.as_any().is::<Md3ScrollView>() {
                    continue;
                }
                if let Some(item) = child.as_any().downcast_ref::<ScrollItem>() {
                    if item.snap.is_some() || item.sticky.is_some() {
                        if let (Some(rect), Some(parent_rect)) =
                            (boxes.get(&item.id), boxes.get(&parent.id()))
                        {
                            out.push(Found {
                                parent: parent.id(),
                                rect: *rect,
                                parent_rect: *parent_rect,
                                snap: item.snap,
                                sticky: item
                                    .sticky
                                    .map(|edge| (edge, item.inset, item.shift.clone())),
                            });
                        }
                    }
                }
                walk(child.as_ref(), boxes, out);
            }
        }
        #[cfg(test)]
        {
            self.collections += 1;
        }
        let mut found = Vec::new();
        for child in &self.content {
            walk(child.as_ref(), boxes, &mut found);
        }
        let (vw, vh) = self.scroll.viewport();
        self.snaps.clear();
        self.stickies.clear();
        for item in &found {
            let r = self.to_content(item.rect, visual);
            if let Some(align) = item.snap {
                if self.scroll.vertical() {
                    self.snaps
                        .push(ScrollAxis::Vertical, align.offset(r.y, r.height, vh));
                }
                if self.scroll.horizontal() {
                    let align = match (self.rtl, align) {
                        (true, SnapAlign::Start) => SnapAlign::End,
                        (true, SnapAlign::End) => SnapAlign::Start,
                        (_, a) => a,
                    };
                    self.snaps
                        .push(ScrollAxis::Horizontal, align.offset(r.x, r.width, vw));
                }
            }
        }
        self.snaps.finish();
        // Stickies: each one's range, bounded by its parent and by the
        // neighbor stickies on the same edge.
        for (index, item) in found.iter().enumerate() {
            let Some((edge, inset, shift)) = &item.sticky else {
                continue;
            };
            let (vertical, far) = match (edge, self.rtl) {
                (StickyEdge::Top, _) => (true, false),
                (StickyEdge::Bottom, _) => (true, true),
                (StickyEdge::Start, false) | (StickyEdge::End, true) => (false, false),
                (StickyEdge::Start, true) | (StickyEdge::End, false) => (false, true),
            };
            if (vertical && !self.scroll.vertical()) || (!vertical && !self.scroll.horizontal()) {
                shift.set((0.0, 0.0));
                continue;
            }
            let r = self.to_content(item.rect, visual);
            let p = self.to_content(item.parent_rect, visual);
            let along = |r: LayoutRect| {
                if vertical {
                    (r.y, r.height)
                } else {
                    (r.x, r.width)
                }
            };
            let (start, len) = along(r);
            let (p_start, p_len) = along(p);
            let mut lo = p_start;
            let mut hi = p_start + p_len - len;
            for (other_index, other) in found.iter().enumerate() {
                if other_index == index || other.parent != item.parent {
                    continue;
                }
                let Some((other_edge, ..)) = &other.sticky else {
                    continue;
                };
                if other_edge != edge {
                    continue;
                }
                let (o_start, o_len) = along(self.to_content(other.rect, visual));
                if !far && o_start > start {
                    hi = hi.min(o_start - len);
                }
                if far && o_start < start {
                    lo = lo.max(o_start + o_len);
                }
            }
            self.stickies.push(Sticky {
                shift: shift.clone(),
                vertical,
                far,
                inset: *inset,
                start,
                len,
                lo,
                hi,
            });
        }
        self.update_stickies();
    }

    /// Moves every sticky to where the current visual offset puts it.
    fn update_stickies(&self) {
        let visual = self.scroll.visual_offset();
        let (vw, vh) = self.scroll.viewport();
        for s in &self.stickies {
            let (view_start, view_len) = if s.vertical {
                (visual.1, vh)
            } else {
                (visual.0, vw)
            };
            let shift = if s.far {
                let pinned = view_start + view_len - s.inset - s.len;
                (pinned.max(s.lo).min(s.start) - s.start).min(0.0)
            } else {
                let pinned = view_start + s.inset;
                (pinned.min(s.hi).max(s.start) - s.start).max(0.0)
            };
            let shift = if shift.is_finite() { shift } else { 0.0 };
            s.shift.set(if s.vertical {
                (0.0, shift)
            } else {
                (shift, 0.0)
            });
        }
    }

    /// One pass of the wheel chain: children first, then this view.
    fn wheel_pass(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if !matches!(event.kind, DomEventKind::Wheel { .. }) {
            return EventResponse::Ignored;
        }
        let content = &mut self.content;
        let child = WheelClaim::offer_children(self.id, target, || match content.first_mut() {
            Some(c) => c.dispatch_event_to_target(target, event, rect),
            None => EventResponse::Ignored,
        });
        if child != EventResponse::Ignored {
            return child;
        }
        // Only when the hit-test target is this view or inside it.
        if WheelClaim::new(self.id, &self.content, target, self.bounds, event)
            .is_some_and(|claim| self.scroll.take_wheel(claim))
        {
            self.after_scroll();
            return EventResponse::Consumed;
        }
        EventResponse::Ignored
    }

    fn pointer(&mut self, target: WidgetId, event: &DomEvent) -> Option<EventResponse> {
        let track = self.bounds;
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } => {
                if !self.bounds.contains_point(x, y)
                    || ScrollbarInteraction::hit(&self.scroll, track, &self.scrollbar, x, y)
                        .is_none()
                    || !self.owns(target)
                {
                    self.bar.take_click();
                    return None;
                }
                self.sync_motion();
                self.bar
                    .pointer_down(&mut self.scroll, track, &self.scrollbar, x, y, &self.snaps);
                self.after_scroll();
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerMove { x, y } if self.bar.is_dragging() => {
                if self
                    .bar
                    .pointer_move(&mut self.scroll, track, &self.scrollbar, x, y)
                {
                    self.after_scroll();
                }
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerUp { button: 0, .. } if self.bar.is_dragging() => {
                self.bar.pointer_up();
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerCancel if self.bar.is_dragging() => {
                self.bar.pointer_up();
                self.bar.take_click();
                Some(EventResponse::Handled)
            }
            // The flag first; the walk of the subtree only when a
            // press on the bar left a click to swallow.
            DomEventKind::Click
                if self.bar.click_pending() && self.owns(target) && self.bar.take_click() =>
            {
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }

    /// Hover over the thumb, seen on the way to the target. `true` when the
    /// look changed.
    fn hover(&mut self, target: WidgetId, event: &DomEvent) -> bool {
        match event.kind {
            DomEventKind::PointerMove { x, y } => {
                if self.bar.hovered().is_none() && !self.scrollbar.near(self.bounds, x, y) {
                    return false;
                }
                if !self.owns(target) {
                    return self.bar.leave();
                }
                let changed =
                    self.bar
                        .pointer_move(&mut self.scroll, self.bounds, &self.scrollbar, x, y);
                // A hover that changes nothing on screen costs no frame.
                let shown = changed && self.bar.show(&self.scrollbar, self.wake.as_ref());
                (changed && self.scrollbar.hover_shows()) || shown
            }
            DomEventKind::PointerLeave if self.bar.hovered().is_some() && self.owns(target) => {
                self.bar.leave() && self.scrollbar.hover_shows()
            }
            _ => false,
        }
    }
}

impl Widget for Md3ScrollView {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    /// Marking the view says nothing of its content, whoever does it.
    fn mark_dirty(&self, kinds: iron_engine_core::core::dirty::Dirty) {
        self.marks.mark(self.retained.flags(), kinds);
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.marks.inside(|| self.retained.clean(&self.content))
    }
    fn tick_idle(&self) -> bool {
        self.marks.inside(|| self.retained.idle(&self.content))
    }
    fn scroll_marks(&self) -> Option<&iron_engine_core::core::dirty::ScrollMarks> {
        Some(&self.marks)
    }

    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        let Some(child) = self.content.first_mut() else {
            return false;
        };
        if iron_engine_core::core::widget::find_widget(child.as_ref(), target).is_none() {
            return false;
        }
        self.reveal = Some(target);
        // Resolved in `prepare_layout`, which runs only on a layout pass.
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        child.request_keyboard_reveal(target);
        true
    }
    fn collect_scroll_focus_candidates(
        &self,
        hits: &[iron_engine_core::core::interaction::WidgetHitBox],
        boxes: &LayoutBoxes,
        out: &mut Vec<WidgetId>,
    ) {
        let Some(view) = hits.iter().find(|hit| hit.id == self.id) else {
            return;
        };
        let viewport = self.bounds.intersect(view.clip);
        if viewport.is_empty() {
            return;
        }
        // Set membership: the loops below test every hit against it, so a
        // `Vec::contains` made Tab order O(focusables x hits x descendants).
        let mut descendants = std::collections::HashSet::new();
        if let Some(child) = self.content.first() {
            iron_engine_core::core::widget::walk_semantic(child.as_ref(), &mut |w| {
                descendants.insert(w.id());
            });
        }
        scroll_focus_candidates(hits, boxes, &descendants, viewport, out);
        if let Some(child) = self.content.first() {
            child.collect_scroll_focus_candidates(hits, boxes, out);
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The offset is a paint shift of the children's origin
        // (`child_paint_offset`), not a negative margin: scrolling relays out nothing.
        self.rtl = ctx.is_rtl();
        self.theme_edges = ctx.scroll_edges;
        self.strings = ctx.strings();
        // A horizontal view keeps its content at the left edge
        // (scroll offsets count from there), and the content mirrors inside
        // itself. Without this, an RTL row would place content wider than the
        // view at a negative x, out of the scroll range.
        let horizontal = self.scroll.horizontal();
        let direction = if horizontal && self.rtl {
            iron_engine_core::layout::Direction::Rtl
        } else {
            iron_engine_core::layout::Direction::Inherit
        };
        // Read first; `as_any_mut` marks the content wholly dirty
        // (and bumps the global mark counter), which on every pass made the
        // content lay out again and dropped every clean record of the tree.
        let stale = self
            .content
            .first()
            .and_then(|c| c.as_any().downcast_ref::<FlexContainer>())
            .is_some_and(|content| content.style.layout_direction != direction);
        if stale {
            if let Some(content) = self
                .content
                .first_mut()
                .and_then(|c| c.as_any_mut().downcast_mut::<FlexContainer>())
            {
                content.style.layout_direction = direction;
                content.mark_dirty(iron_engine_core::core::dirty::Dirty::LAYOUT);
            }
        }
        let mut style = self.style.clone();
        style.min_height = CssValue::Dp(0.0);
        if horizontal {
            style.min_width = CssValue::Dp(0.0);
            style.layout_direction = iron_engine_core::layout::Direction::Ltr;
        }
        // A classic scrollbar keeps a stable gutter beside the content.
        let (gv, gh) = self.gutters();
        if gv > 0.0 {
            style.padding_right = CssValue::Dp(gv);
        }
        if gh > 0.0 {
            style.padding_bottom = CssValue::Dp(gh);
        }
        // A clean view whose effective style (gutters, direction and
        // the public `style` included) and context did not change keeps its
        // node; the memo compares them.
        use iron_engine_core::core::dirty::RetainedContainer;
        let key = RetainedContainer::children_key(&self.content);
        // A content laid out again (or under another context or
        // engine) may have moved its items in content space.
        let seen = (engine.id(), *ctx);
        let still = self.last_layout == Some(seen)
            && self.marks.inside(|| {
                self.content
                    .iter()
                    .all(|c| c.retained_layout() && c.layout_clean())
            });
        if still {
            engine.note_still_content();
        } else {
            self.marks.content_laid_out();
        }
        self.last_layout = Some(seen);
        if self.layout_clean() {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child = match self.content.first_mut() {
            Some(c) => self.marks.inside(|| c.laid_out(engine, ctx)),
            None => engine.fallback_leaf_node(),
        };
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &[child]);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }
    fn child_paint_offset(&self) -> (f32, f32) {
        self.scroll.paint_offset()
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }
    fn is_focusable(&self) -> bool {
        self.scroll.can_scroll()
    }
    /// The view is a group that scrolls: its offsets and their range
    /// reach assistive technology, which pages it with the scroll actions
    /// (they arrive as Page Up / Page Down). It took the keyboard focus with
    /// no node of its own. A view whose content fits (not focusable) stays
    /// out of the tree, as before.
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        if !self.is_focusable() {
            return None;
        }
        let (x, y) = (self.scroll.offset_x(), self.scroll.offset_y());
        let (x_max, y_max) = self.scroll.max_offset();
        Some(
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::Group,
                rect,
            )
            .with_focusable(self.is_focusable())
            .with_label(
                self.label
                    .clone()
                    .unwrap_or_else(|| self.strings.scroll_area.to_string()),
            )
            .with_scroll(iron_engine_core::core::accessibility::AccessibleScroll {
                x,
                x_max,
                y,
                y_max,
            }),
        )
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.bar.is_dragging() {
            return Some(self.id);
        }
        self.content.iter().find_map(|c| c.active_capture_widget())
    }
    fn set_wakeup_notifier(&mut self, wakeup: ScrollWake) {
        iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wakeup);
        self.wake = Some(wakeup.clone());
        for child in &mut self.content {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.scroll.set_reduced_motion(reduced);
        self.update_stickies();
        for child in &mut self.content {
            child.set_reduced_motion(reduced);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self
            .label_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.label = Some(label);
        }
        let mut active = false;
        let content = &mut self.content;
        self.marks.inside(|| {
            for child in content {
                active |= tick_child(child.as_mut(), dt);
            }
        });
        self.sync_motion();
        let before = self.scroll.visual_offset();
        let moving = self.scroll.tick(dt, &self.snaps);
        if before != self.scroll.visual_offset() {
            self.after_scroll();
        }
        let reduced = self.scroll.reduced_motion();
        let bar = self.bar.tick(dt, &self.scrollbar, reduced);
        active || moving || bar
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        theme: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.scheme.set(theme.motion_scheme());
    }
    /// The view orders what its content raises (stuck headers) and its own
    /// scrollbar above the content, inside its own subtree: a sibling
    /// painted after the view (a panel floating over a list) covers both
    /// (IMM-V7). On the flat paint path, which draws every primitive and
    /// then every text, the content's text still draws over the bar.
    fn is_stacking_context(&self) -> bool {
        true
    }
    fn requires_ordered_paint(&self) -> bool {
        self.edge_effect().is_some() || self.content.iter().any(|c| c.requires_ordered_paint())
    }
    fn raised_materials(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::scene::PaintCommand>,
    ) {
        if let Some(edges) = self.edge_effect() {
            edges.paint(&self.scroll, r, clip, theme, out);
        }
    }
    /// The scrollbar, after the content and the stuck headers.
    fn render_raised(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        paint_scrollbars(
            &self.scroll,
            r,
            clip,
            theme,
            &self.scrollbar,
            &self.bar,
            out,
        );
    }
    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        if let DomEventKind::KeyDown { key_code, .. } = event.kind {
            let Some(key) = KeyCode::from_vk(key_code) else {
                return EventResponse::Ignored;
            };
            self.sync_motion();
            return if self.scroll.handle_key_with(key, &self.snaps) {
                self.after_scroll();
                EventResponse::Consumed
            } else {
                EventResponse::Ignored
            };
        }
        EventResponse::Ignored
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if let Some(response) = self.pointer(target, event) {
            // The scrollbar took the pointer (press, drag, release): its look
            // may have changed even when the offset did not.
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::PAINT);
            return response;
        }
        match event.kind {
            DomEventKind::Wheel { .. } => {
                self.sync_motion();
                return chain_wheel(|| self.wheel_pass(target, event, rect));
            }
            DomEventKind::ScrollEnd {
                velocity_x,
                velocity_y,
            } => {
                // Every view on the path lets go; the last to move flings.
                let content = &mut self.content;
                let child =
                    WheelClaim::offer_children(self.id, target, || match content.first_mut() {
                        Some(c) => c.dispatch_event_to_target(target, event, rect),
                        None => EventResponse::Ignored,
                    });
                self.sync_motion();
                let (vx, vy) = WheelClaim::end_velocity(
                    self.id,
                    &self.content,
                    target,
                    (velocity_x, velocity_y),
                );
                let mine = self.scroll.end_gesture(vx, vy, &self.snaps);
                if mine {
                    self.after_scroll();
                }
                // Ignored even when taken: the end reaches every scroll view.
                return child;
            }
            _ => {}
        }
        if target == self.id {
            return self.handle_event(event, rect);
        }
        let hovered = self.hover(target, event);
        let child = match self.content.first_mut() {
            Some(c) => c.dispatch_event_to_target(target, event, rect),
            None => EventResponse::Ignored,
        };
        if hovered {
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::PAINT);
            child.merge(EventResponse::Handled)
        } else {
            child
        }
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let moved = self.measure(boxes);
        let child = self
            .content
            .first_mut()
            .is_some_and(|c| iron_engine_core::core::widget::prepare_child(c.as_mut(), boxes));
        let mut revealed = false;
        if !child {
            let animating = self.scroll.is_animating();
            let visual = self.scroll.visual_offset();
            if let Some(id) = self.reveal.take() {
                if let Some(r) = boxes.get(&id) {
                    // Boxes already carry the paint shift: back to content space.
                    let mut rect = self.to_content(*r, visual);
                    // Covered foot (a standard sheet on top): grow the rect
                    // by the covered height so it ends above the cover.
                    let covered = self.covered_foot();
                    rect.height += covered.min(self.bounds.height - rect.height).max(0.0);
                    self.sync_motion();
                    revealed = self.scroll.reveal_with(rect, self.focus_behavior);
                }
            }
            if let Some(ScrollRequest::IntoView {
                target,
                inline,
                block,
                behavior,
            }) = self.pending
            {
                if let Some(r) = boxes.get(&target) {
                    self.pending = None;
                    let rect = self.to_content(*r, visual);
                    self.sync_motion();
                    revealed |=
                        self.scroll
                            .scroll_into_view(rect, inline, block, behavior, &self.snaps);
                }
            }
            if revealed {
                self.after_scroll();
            }
            self.wake_if_started(animating);
        }
        moved || revealed || child
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        // The boxes were collected with the current paint shift.
        let visual = self.scroll.visual_offset();
        let extents = (self.scroll.viewport(), self.scroll.content());
        self.measure(boxes);
        if let Some(c) = self.content.first_mut() {
            iron_engine_core::core::widget::place_child(c.as_mut(), boxes);
        }
        if let Some(state) = self.scroll.state().filter(|state| state.has_targets()) {
            state.store_targets(|id| boxes.get(&id).map(|r| self.to_content(*r, visual)));
        }
        // A pass that only moved the offset keeps the items (they
        // are in content space): the stickies follow the offset, nothing
        // else. A real layout collects them again.
        let key = self.items_key();
        if self.items_from == Some(key) {
            self.update_stickies();
            return;
        }
        self.items_from = Some(key);
        let before = std::mem::take(&mut self.snaps);
        self.collect_items(boxes, visual);
        if (before != self.snaps || extents != (self.scroll.viewport(), self.scroll.content()))
            && self.scroll.resnap(&self.snaps)
        {
            self.after_scroll();
        }
    }
}

/// The focusable descendants of a scroll view that are out of view
/// (clipped away) but would show if scrolled to: those whose place, the
/// viewport, is not wholly covered by a box painted above them that is not
/// part of the view's content (or a descendant whose box moved since the
/// layout). Pushed to `out` in paint order.
///
/// Every candidate is tested against the same rectangle, the viewport, and
/// the covers above a candidate only grow as candidates go down the paint
/// order. So the covers are subtracted once, from the top down, and the
/// first one that leaves nothing of the viewport splits the candidates: the
/// ones above it show, the ones below are hidden. That is the answer of
/// testing each candidate on its own (`scroll_focus_candidate_alone`, which
/// ran the whole focus order once per candidate: 17 ms for 1,000 controls
/// below the fold on every Tab), in one pass. Boxes with an affine geometry
/// keep the test per candidate.
fn scroll_focus_candidates(
    hits: &[iron_engine_core::core::interaction::WidgetHitBox],
    boxes: &LayoutBoxes,
    descendants: &std::collections::HashSet<WidgetId>,
    viewport: LayoutRect,
    out: &mut Vec<WidgetId>,
) {
    let candidate = |hit: &iron_engine_core::core::interaction::WidgetHitBox| {
        hit.is_focusable
            && descendants.contains(&hit.id)
            && !hit.rect.is_empty()
            && hit.rect.intersect(hit.clip).is_empty()
    };
    if hits.iter().any(|hit| hit.geometry.is_some()) {
        for hit in hits.iter().filter(|hit| candidate(hit)) {
            if scroll_focus_candidate_alone(hits, boxes, descendants, viewport, hit) {
                out.push(hit.id);
            }
        }
        return;
    }
    let covers_view = |other: &iron_engine_core::core::interaction::WidgetHitBox| {
        !descendants.contains(&other.id) || boxes.get(&other.id).is_some_and(|r| *r != other.rect)
    };
    let mut covers: Vec<((u32, usize), LayoutRect, WidgetId)> = hits
        .iter()
        .enumerate()
        .filter(|(_, other)| covers_view(other))
        .map(|(index, other)| {
            (
                (other.z_layer, index),
                other.rect.intersect(other.clip),
                other.id,
            )
        })
        .collect();
    covers.sort_by_key(|cover| std::cmp::Reverse(cover.0));
    let mut visible = vec![viewport];
    let mut covered_below = None;
    for (key, cover, _) in &covers {
        if cover.is_empty() || viewport.intersect(*cover).is_empty() {
            continue;
        }
        visible = visible
            .into_iter()
            .flat_map(|r| r.subtract(*cover))
            .collect();
        if !visible.iter().any(|r| !r.is_empty()) {
            covered_below = Some(*key);
            break;
        }
    }
    for (index, hit) in hits.iter().enumerate().filter(|(_, hit)| candidate(hit)) {
        // A candidate that is also a cover (its box moved) is not covered by
        // itself: tested on its own.
        if covers.iter().any(|(_, _, id)| *id == hit.id) {
            if scroll_focus_candidate_alone(hits, boxes, descendants, viewport, hit) {
                out.push(hit.id);
            }
            continue;
        }
        if covered_below.is_none_or(|key| (hit.z_layer, index) > key) {
            out.push(hit.id);
        }
    }
}

/// One candidate of [`scroll_focus_candidates`], tested on its own: the
/// focus order of the candidate moved to the viewport among the boxes that
/// can cover it.
fn scroll_focus_candidate_alone(
    hits: &[iron_engine_core::core::interaction::WidgetHitBox],
    boxes: &LayoutBoxes,
    descendants: &std::collections::HashSet<WidgetId>,
    viewport: LayoutRect,
    hit: &iron_engine_core::core::interaction::WidgetHitBox,
) -> bool {
    let test: Vec<_> = hits
        .iter()
        .filter_map(|other| {
            if other.id == hit.id {
                Some(iron_engine_core::core::interaction::WidgetHitBox {
                    rect: viewport,
                    clip: viewport,
                    ..hit.clone()
                })
            } else if !descendants.contains(&other.id)
                || boxes.get(&other.id).is_some_and(|r| *r != other.rect)
            {
                Some(iron_engine_core::core::interaction::WidgetHitBox {
                    is_focusable: false,
                    ..other.clone()
                })
            } else {
                None
            }
        })
        .collect();
    iron_engine_core::core::interaction::InteractionManager::focus_order(&test).contains(&hit.id)
}

#[cfg(test)]
mod focus_candidates_r50 {
    use super::*;
    use iron_engine_core::core::interaction::WidgetHitBox;

    /// The one-pass answer is the per-candidate answer, on random scenes:
    /// candidates above and below the fold, covers outside the view at
    /// random layers and places, descendants whose box moved.
    #[test]
    fn one_pass_matches_testing_each_candidate_alone() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n.max(1)
        };
        let viewport = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
        let mut compared = 0;
        for _ in 0..400 {
            let mut hits = Vec::new();
            let mut descendants = std::collections::HashSet::new();
            let mut boxes = LayoutBoxes::default();
            for _ in 0..(5 + next(40)) {
                let id = WidgetId::next();
                let inside = next(3) != 0;
                let below = next(2) == 0;
                let y = if below {
                    400.0 + next(2000) as f32
                } else {
                    next(280) as f32
                };
                let rect = if inside {
                    LayoutRect::new(next(380) as f32, y, 20.0 + next(80) as f32, 20.0)
                } else {
                    LayoutRect::new(
                        next(300) as f32,
                        next(250) as f32,
                        next(400) as f32,
                        next(300) as f32,
                    )
                };
                let clip = if inside {
                    viewport
                } else {
                    LayoutRect::new(0.0, 0.0, 800.0, 600.0)
                };
                if inside {
                    descendants.insert(id);
                    let moved = next(10) == 0;
                    boxes.insert(
                        id,
                        if moved {
                            LayoutRect::new(1.0, 1.0, 1.0, 1.0)
                        } else {
                            rect
                        },
                    );
                }
                hits.push(WidgetHitBox {
                    geometry: None,
                    id,
                    rect,
                    clip,
                    z_layer: next(3) as u32,
                    is_focusable: next(4) != 0,
                });
            }
            let mut fast = Vec::new();
            scroll_focus_candidates(&hits, &boxes, &descendants, viewport, &mut fast);
            let alone: Vec<WidgetId> = hits
                .iter()
                .filter(|hit| {
                    hit.is_focusable
                        && descendants.contains(&hit.id)
                        && !hit.rect.is_empty()
                        && hit.rect.intersect(hit.clip).is_empty()
                })
                .filter(|hit| {
                    scroll_focus_candidate_alone(&hits, &boxes, &descendants, viewport, hit)
                })
                .map(|hit| hit.id)
                .collect();
            assert_eq!(fast, alone);
            compared += alone.len();
        }
        assert!(compared > 100, "the scenes had candidates: {compared}");
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod focus_bench {
    use super::*;
    use iron_engine_core::core::interaction::WidgetHitBox;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    /// Micro-benchmark of `collect_scroll_focus_candidates` (Tab order) with
    /// 2 000 descendants, 40 of them focusable and scrolled out of view.
    /// `IRON_BENCH_SAMPLES=<file>` appends the samples for `iron-bench compare`.
    /// With `IRON_TIME_BUDGETS` set the median is held to a budget.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn bench_scroll_focus_candidates() {
        let mut col = FlexContainer::col();
        for _ in 0..2_000 {
            col = col.with_child(FlexContainer::col());
        }
        let mut view = Md3ScrollView::new(col);
        let viewport = LayoutRect::new(0.0, 0.0, 400.0, 400.0);
        let mut ids = Vec::new();
        iron_engine_core::core::widget::walk_semantic(&view, &mut |w| ids.push(w.id()));
        view.bounds = viewport;
        let hit = |id, y: f32, focusable| WidgetHitBox {
            geometry: None,
            id,
            rect: LayoutRect::new(0.0, y, 400.0, 20.0),
            clip: viewport,
            z_layer: 0,
            is_focusable: focusable,
        };
        let mut hits = vec![WidgetHitBox {
            rect: viewport,
            ..hit(view.id, 0.0, false)
        }];
        for (i, id) in ids.iter().skip(1).enumerate() {
            hits.push(hit(*id, 1_000.0 + i as f32 * 20.0, i % 50 == 0));
        }
        let boxes: LayoutBoxes = hits.iter().map(|h| (h.id, h.rect)).collect();
        let mut samples = Vec::new();
        for _ in 0..30 {
            let t = std::time::Instant::now();
            let mut out = Vec::new();
            view.collect_scroll_focus_candidates(&hits, &boxes, &mut out);
            samples.push(t.elapsed().as_secs_f64() * 1e3);
            assert!(out.len() >= 40);
        }
        let line = format!(
            "scroll_focus_2000\t{}\n",
            samples
                .iter()
                .map(|s| format!("{s:.4}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        println!("{line}");
        if let Ok(path) = std::env::var("IRON_BENCH_SAMPLES") {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = f.write_all(line.as_bytes());
            }
        }
        if time_budgets() {
            // About 0.096 ms in release on Windows; the limit leaves room for a
            // slower run.
            let mut sorted = samples.clone();
            sorted.sort_by(f64::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(f64::NAN);
            assert!(median < 0.25, "{median:.4} ms");
        }
    }
}
