//! # Layout tree and geometry resolution
//!
//! Connects the `iron-layout` flexbox and grid computation to
//! absolute bounding boxes ([`LayoutRect`]).
// Hot per-frame path (tessellation, glyph shaping/atlas, layout); indices are produced by the same loop over the same buffers.
#![allow(clippy::indexing_slicing)]

use crate::css::flexbox::FlexDivStyle;
use crate::css::values::CssContext;
use iron_layout::{
    AvailableSpace, GridTemplate, Layout, LayoutError, LayoutTree, Length, NodeId, Size,
    Style as LayoutStyle,
};
use std::cell::RefCell;
use std::rc::Rc;

/// A point in logical dp, the origin a node's layout is offset by.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

impl Point {
    /// The origin.
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    /// Creates a point.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

pub use iron_semantics::geometry::LayoutRect;

/// The rectangle of each widget, by its id: what a layout hands to
/// [`prepare_layout`](crate::core::widget::Widget::prepare_layout) and
/// [`update_layout_boxes`](crate::core::widget::Widget::update_layout_boxes),
/// and what a painted frame leaves in
/// [`box_map`](crate::core::widget::RenderOutput::box_map). It is read and
/// written for every widget of a window, so it uses the hasher for ids:
/// `LayoutBoxes::default()` makes an empty one.
pub type LayoutBoxes = std::collections::HashMap<
    crate::core::widget::WidgetId,
    LayoutRect,
    crate::core::id_hash::IdBuildHasher,
>;

/// The retained nodes one widget claimed in a pass (see
/// [`LayoutEngine::span_since`]). A container keeps one per child and hands
/// the clean ones back without asking them again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotSpan {
    first: u32,
    last: u32,
    count: usize,
    /// The node of the last one: the widget's own.
    node: NodeId,
    /// Claim numbers of the first and last one: the span is stale once
    /// another widget claimed them.
    serials: (u64, u64),
}

impl SlotSpan {
    /// Whether `node` is the last node of the span.
    pub(crate) fn ends_in(&self, node: NodeId) -> bool {
        self.node == node
    }
}

/// Keeps the claims of one child apart (see [`LayoutEngine::begin_child`]).
#[derive(Debug)]
#[must_use]
pub(crate) struct ChildFence(u32);

/// Layout tree manager for iron_engine_ui, on the `iron-layout` engine.
///
/// The tree is **retained** between passes. Within a pass
/// (`begin_pass` up to the next `compute_layout`) each node request reuses,
/// in creation order, the node from the previous pass; style, children and measures are only
/// written to the tree when they really changed, and the tree itself invalidates the node
/// and its ancestors. Untouched nodes keep their cache and are not recomputed.
/// Outside a pass (tests, direct use) each call creates a new node, as before.
#[derive(Debug)]
pub struct LayoutEngine {
    id: u64,
    /// Inherited before layout so newly mounted animated children honor policy.
    pub reduced_motion: Option<bool>,
    /// Diagnostics for the most recent pre-paint layout transaction.
    pub stabilization: LayoutStabilization,
    /// CPU time of the last frame's layout in ms (0 when
    /// [`render_widget_tree`](crate::core::widget::render_widget_tree) reused it).
    pub last_layout_ms: f64,
    /// That time by part (all zero when the layout was reused).
    pub last_layout_parts: LayoutParts,
    /// Embedded viewport transactions, including failures isolated from the host tree.
    pub embedded: Vec<(crate::core::widget::WidgetId, LayoutStabilization)>,
    /// The map of widget rectangles a layout builds, kept between
    /// layouts so that each one fills a map that already has its size
    /// instead of growing a new one. Taken out while a layout runs.
    pub(crate) geometry: LayoutBoxes,
    /// What `geometry` was collected from, while it still holds.
    pub(crate) collected: Option<crate::core::widget::moved_boxes::Collected>,
    /// Scrolling widgets that found their content unchanged in this layout.
    pub(crate) still_contents: u32,
    /// The styles and contexts of the last layouts recorded, for the records
    /// that come with the same ones.
    styles: RefCell<Recent<FlexDivStyle>>,
    contexts: RefCell<Recent<CssContext>>,
    tree: LayoutTree,
    last_computed: Option<(NodeId, u32, u32)>,
    layout_dirty: bool,
    /// System areas (status bar, gesture bar, cutout) the root keeps
    /// clear, in dp: top, right, bottom, left.
    safe_area: [f32; 4],
    /// The root is laid out under the safe areas too.
    covers_safe_area: bool,
    /// Height of the on-screen keyboard over the window bottom, in dp.
    keyboard_inset: f32,
    /// Tallest keyboard since the viewport last changed size, and
    /// that size (for the small viewport units).
    keyboard_peak: (f32, (u32, u32)),
    /// `css::values::env_reads` when each slot cursor was first
    /// asked for in this pass (`u64::MAX`: not asked), so a retained layout
    /// knows whether it read the environment.
    env_marks: std::cell::RefCell<Vec<u64>>,
    /// Text and height measures, shared with the measure functions the tree calls.
    measures: Rc<RefCell<Measures>>,
    /// Nodes kept between passes, by their entry in `order` (`None`: free,
    /// or an entry that holds no node).
    slots: Vec<Option<Slot>>,
    slot_of: NodeMap<u32>,
    /// The order the nodes are claimed in.
    order: super::slots::SlotOrder,
    /// What this pass claimed or handed back so far, in order: its length is
    /// the slot cursor. The inside of a subtree handed back whole is `None`.
    passed: Vec<Option<u32>>,
    /// The entries claimed in this pass, to write into the tree.
    claimed: Vec<u32>,
    /// Subtrees handed back in this pass.
    handed_back: u32,
    /// A subtree was asked for twice in this pass: what is still ahead of
    /// the cursor is no longer known, so nothing is moved until the next.
    asked_twice: bool,
    /// Next `Slot::serial`.
    next_serial: u64,
    in_pass: bool,
    metrics: Option<crate::core::metrics::UiMetrics>,
    metrics_epoch: u64,
    retention: bool,
    /// `TextLayout::font_revision` the measured sizes were computed with.
    font_revision: u64,
    retrying: bool,
    pass_id: u64,
    reported: LayoutStats,
    stats: LayoutStats,
    painted: std::cell::Cell<u64>,
    painted_dirty: std::cell::Cell<u64>,
    /// Root node and context of the last complete layout, for paint-only frames.
    last_frame: Option<(NodeId, CssContext)>,
    /// (reduced motion, widget ids allocated) when the policy was last pushed.
    motion_pushed: Option<(bool, u64)>,
}

/// Cumulative work of one [`LayoutEngine`]. Take two snapshots and
/// subtract them with [`LayoutStats::since`] to measure an interval.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayoutStats {
    /// Layout passes started (`begin_pass`).
    pub passes: u64,
    /// Nodes requested by widgets, whether new or reused.
    pub nodes_synced: u64,
    /// Requested nodes that had no retained node to reuse.
    pub nodes_created: u64,
    /// Requested nodes that reused a node retained from an earlier pass.
    pub nodes_reused: u64,
    /// Retained nodes whose style, children, measure or context really changed.
    pub nodes_changed: u64,
    /// Retained nodes released because the tree got smaller.
    pub nodes_removed: u64,
    /// Nodes with an empty cache (dirty) when a solve started: the work set.
    pub nodes_laid_out: u64,
    /// Calls to the intrinsic text/height measure callbacks inside solves.
    pub measure_calls: u64,
    /// Of those, the ones that really evaluated the measure (the rest were
    /// answered from the per-node memo of earlier answers).
    pub measure_evals: u64,
    /// Layout solves that actually ran.
    pub solves: u64,
    /// Solves skipped because nothing changed since the last one.
    pub solves_skipped: u64,
    /// Layouts of a frame that only scrolled: the boxes of the content were
    /// moved instead of collected again.
    pub boxes_moved: u64,
    /// Widgets visited by the paint traversal.
    pub nodes_painted: u64,
    /// Subtrees whose widget traversal was skipped because they were clean.
    pub subtrees_reused: u64,
    /// Retained nodes inside those subtrees (never even asked for).
    pub nodes_skipped: u64,
    /// Painted widgets whose paint or text flag was set (the rest were clean).
    pub nodes_paint_dirty: u64,
    /// Frames that reused the previous layout whole (paint-only frames).
    pub frames_reused: u64,
}

impl LayoutStats {
    /// Field-wise sum, to accumulate deltas.
    pub fn plus(self, other: Self) -> Self {
        Self {
            passes: self.passes.saturating_add(other.passes),
            nodes_synced: self.nodes_synced.saturating_add(other.nodes_synced),
            nodes_created: self.nodes_created.saturating_add(other.nodes_created),
            nodes_reused: self.nodes_reused.saturating_add(other.nodes_reused),
            nodes_changed: self.nodes_changed.saturating_add(other.nodes_changed),
            nodes_removed: self.nodes_removed.saturating_add(other.nodes_removed),
            nodes_laid_out: self.nodes_laid_out.saturating_add(other.nodes_laid_out),
            measure_calls: self.measure_calls.saturating_add(other.measure_calls),
            measure_evals: self.measure_evals.saturating_add(other.measure_evals),
            solves: self.solves.saturating_add(other.solves),
            solves_skipped: self.solves_skipped.saturating_add(other.solves_skipped),
            boxes_moved: self.boxes_moved.saturating_add(other.boxes_moved),
            nodes_painted: self.nodes_painted.saturating_add(other.nodes_painted),
            subtrees_reused: self.subtrees_reused.saturating_add(other.subtrees_reused),
            nodes_skipped: self.nodes_skipped.saturating_add(other.nodes_skipped),
            nodes_paint_dirty: self
                .nodes_paint_dirty
                .saturating_add(other.nodes_paint_dirty),
            frames_reused: self.frames_reused.saturating_add(other.frames_reused),
        }
    }
    /// Field-wise difference between two snapshots of the same engine.
    pub fn since(self, earlier: Self) -> Self {
        Self {
            passes: self.passes.saturating_sub(earlier.passes),
            nodes_synced: self.nodes_synced.saturating_sub(earlier.nodes_synced),
            nodes_created: self.nodes_created.saturating_sub(earlier.nodes_created),
            nodes_reused: self.nodes_reused.saturating_sub(earlier.nodes_reused),
            nodes_changed: self.nodes_changed.saturating_sub(earlier.nodes_changed),
            nodes_removed: self.nodes_removed.saturating_sub(earlier.nodes_removed),
            nodes_laid_out: self.nodes_laid_out.saturating_sub(earlier.nodes_laid_out),
            measure_calls: self.measure_calls.saturating_sub(earlier.measure_calls),
            measure_evals: self.measure_evals.saturating_sub(earlier.measure_evals),
            solves: self.solves.saturating_sub(earlier.solves),
            solves_skipped: self.solves_skipped.saturating_sub(earlier.solves_skipped),
            boxes_moved: self.boxes_moved.saturating_sub(earlier.boxes_moved),
            nodes_painted: self.nodes_painted.saturating_sub(earlier.nodes_painted),
            nodes_skipped: self.nodes_skipped.saturating_sub(earlier.nodes_skipped),
            nodes_paint_dirty: self
                .nodes_paint_dirty
                .saturating_sub(earlier.nodes_paint_dirty),
            subtrees_reused: self.subtrees_reused.saturating_sub(earlier.subtrees_reused),
            frames_reused: self.frames_reused.saturating_sub(earlier.frames_reused),
        }
    }
}

/// Sizes a measure was asked: known width/height and the available width.
type MeasureKey = (Option<u32>, Option<u32>, (u8, u32));

/// A map by node: an id the tree hands out, looked up for every node a pass
/// touches.
type NodeMap<T> = std::collections::HashMap<NodeId, T, crate::core::id_hash::IdBuildHasher>;

/// Answers a node's measure already gave, by what was asked.
type MeasureAnswers = NodeMap<Vec<(MeasureKey, Size<f32>)>>;

/// The intrinsic measures of the leaves, read by the measure function each
/// measured node carries in the tree.
#[derive(Debug, Default)]
struct Measures {
    text: NodeMap<TextMeasure>,
    height: NodeMap<HeightMeasure>,
    /// The node's preferred and maximum width in points, from its style.
    widths: NodeMap<(Option<f32>, Option<f32>)>,
    /// The node's top padding plus top border in points (where its text starts).
    tops: NodeMap<f32>,
    /// Answers already given by each measure (they depend only on the sizes asked
    /// and on data that, when it changes, drops the node's entry).
    memo: MeasureAnswers,
    calls: u64,
    evals: u64,
}

fn points(length: Length) -> Option<f32> {
    match length {
        Length::Points(v) if v.is_finite() => Some(v),
        _ => None,
    }
}

impl Measures {
    fn forget(&mut self, node: NodeId) {
        self.text.remove(&node);
        self.height.remove(&node);
        self.widths.remove(&node);
        self.tops.remove(&node);
        self.memo.remove(&node);
    }

    /// The first baseline of a text leaf, from the top of its border
    /// box, as the text widgets draw it; other leaves answer their bottom.
    fn baseline(&self, id: NodeId, height: f32) -> f32 {
        match self.text.get(&id) {
            Some(m) if m.fixed_height == 0.0 => {
                self.tops.get(&id).copied().unwrap_or(0.0)
                    + m.line_height * 0.5
                    + crate::text::layout::baseline_offset(m.size_dp)
            }
            _ => height,
        }
    }

    fn set_widths(&mut self, node: NodeId, style: &LayoutStyle) {
        self.widths.insert(
            node,
            (points(style.size.width), points(style.max_size.width)),
        );
        let top = |edges: &iron_layout::Edges<Length>| {
            points(edges.resolve(iron_layout::PhysicalEdge::Top, iron_layout::Direction::Ltr))
        };
        let border = style
            .border
            .resolve(iron_layout::PhysicalEdge::Top, iron_layout::Direction::Ltr)
            .unwrap_or(0.0);
        self.tops
            .insert(node, top(&style.padding).unwrap_or(0.0) + border);
    }

    /// The content size of a measured leaf: text follows CSS intrinsic
    /// sizing, a height measure answers for the width it gets.
    fn measure(
        &mut self,
        id: NodeId,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Size<f32> {
        let m = self.text.get(&id);
        let height_measure = self.height.get(&id);
        if m.is_none() && height_measure.is_none() {
            return Size::new(0.0, 0.0);
        }
        self.calls += 1;
        let space = match available.width {
            AvailableSpace::Definite(w) => (0u8, w.to_bits()),
            AvailableSpace::MinContent => (1, 0),
            AvailableSpace::MaxContent => (2, 0),
        };
        let asked: MeasureKey = (
            known.width.map(f32::to_bits),
            known.height.map(f32::to_bits),
            space,
        );
        let remembered = self.memo.get(&id).and_then(|answers| {
            answers
                .iter()
                .find(|(key, _)| *key == asked)
                .map(|(_, size)| *size)
        });
        if let Some(size) = remembered {
            return size;
        }
        self.evals += 1;
        let (style_width, max_width) = self.widths.get(&id).copied().unwrap_or((None, None));
        // LAY-02: text follows CSS intrinsic sizing. A definite space
        // yields fit-content (never wider than the text needs), the
        // max-content probe the longest line and the min-content probe
        // the longest unbreakable word. Answering the whole available
        // width made flex rows greedy and let AdaptiveBox oscillate.
        let m_weight = m.map_or(0, |m| m.weight);
        let m_font = m
            .and_then(|m| m.wrap.options)
            .map(|o| o.font())
            .unwrap_or_default();
        let intrinsic = |space: AvailableSpace, m: &TextMeasure| {
            let width = match space {
                // The minimum by the rules of the wrap that then counts
                // the lines: the styled wrap with its hyphenation,
                // or the plain one.
                AvailableSpace::MinContent => match m.wrap.options {
                    Some(options) => crate::text::layout::min_content_width_with(
                        &m.text, m.size_dp, m_weight, options,
                    ),
                    None => crate::text::layout::min_content_width(
                        &m.text, m.size_dp, m_weight, &m_font,
                    ),
                },
                _ => {
                    let max_content = crate::text::layout::max_content_width(
                        &m.text, m.size_dp, m_weight, &m_font,
                    );
                    match space {
                        AvailableSpace::Definite(w) => {
                            max_content.min((w - m.horizontal_padding).max(0.0))
                        }
                        _ => max_content,
                    }
                }
            };
            width.ceil() + m.horizontal_padding
        };
        let mut width = known.width.unwrap_or_else(|| match (m, available.width) {
            (Some(m), space) => intrinsic(space, m),
            (None, AvailableSpace::Definite(w)) => w,
            (None, _) => style_width.unwrap_or(320.0),
        });
        if let Some(max) = max_width {
            width = width.min(max);
        }
        let height = if let Some(measure) = height_measure {
            (measure.1)(width)
        } else if let Some(m) = m {
            let avail = (width - m.horizontal_padding).max(1.0);
            let lines = if m.text.is_empty() {
                0
            } else if let Some(options) = m.wrap.options {
                crate::text::layout::wrap_lines_with(&m.text, m.size_dp, m.weight, avail, options)
                    .len()
            } else {
                crate::text::layout::measured_line_count(&m.text, m.size_dp, m.weight, avail)
            };
            let lines = m.wrap.max_lines.map_or(lines, |max| lines.min(max));
            m.fixed_height + lines as f32 * m.line_height
        } else {
            0.0
        };
        let size = Size::new(width, known.height.unwrap_or(height));
        let answers = self.memo.entry(id).or_default();
        if answers.len() >= 8 {
            answers.remove(0);
        }
        answers.push((asked, size));
        size
    }
}

/// The measure function a measured node carries: it reads the shared measures.
/// The baseline function a measured node carries (see `Measures::baseline`).
fn baseline_fn(measures: &Rc<RefCell<Measures>>, id: NodeId) -> iron_layout::BaselineFn {
    let measures = Rc::clone(measures);
    Box::new(move |_width, height| measures.borrow().baseline(id, height))
}

fn measure_fn(measures: &Rc<RefCell<Measures>>, id: NodeId) -> iron_layout::MeasureFn {
    let measures = Rc::clone(measures);
    Box::new(move |known, available| {
        #[cfg(feature = "inspector")]
        {
            crate::core::widget::timing::measure(id, || {
                measures.borrow_mut().measure(id, known, available)
            })
        }
        #[cfg(not(feature = "inspector"))]
        {
            measures.borrow_mut().measure(id, known, available)
        }
    })
}

/// A node kept alive between passes together with what the widget asked for.
#[derive(Debug)]
struct Slot {
    node: NodeId,
    desired: LayoutStyle,
    /// Grid tracks when the node is a grid container.
    grid: Option<GridTemplate>,
    children: Vec<NodeId>,
    /// The tree currently holds a measure function for the node.
    has_context: bool,
    /// The widget asked for a measure context in this pass.
    wants_context: bool,
    /// The measure installed in this pass differs from the retained one.
    measure_changed: bool,
    /// This pass gave the node new children.
    relinked: bool,
    /// Pass in which the node was last claimed, or handed back as the first
    /// of a subtree.
    passed: u64,
    /// Fresh number every time a widget claims the slot. A retained record
    /// that skips its layout checks it: same position and same `NodeId` are
    /// not enough, because another subtree with the same shape may have
    /// claimed the same slots in between (a hidden screen and the one shown
    /// in its place) and left its own sizes there.
    serial: u64,
    /// Pass in which the node was last handed back as the root of a subtree
    /// nobody asked.
    handed_back: u64,
    /// `serial` and the run of the solver when the widgets of the subtree
    /// said that their place makes no difference to them: they are not asked
    /// again while neither they nor the solver changed anything in it.
    placeless: Option<(u64, u32)>,
}

/// The time of a layout by part, in milliseconds, all its passes added up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayoutParts {
    /// The widgets building their nodes.
    pub build: f64,
    /// The tree taking the changes, and the solver with the texts it measures.
    pub solve: f64,
    /// Collecting the rectangle of every widget.
    pub geometry: f64,
    /// The widgets that adjust themselves to their rectangles.
    pub prepare: f64,
    /// Handing every widget its final rectangle.
    pub boxes: f64,
}

/// The last few different values seen, so that equal ones are kept once.
#[derive(Debug)]
struct Recent<T> {
    values: Vec<Rc<T>>,
    /// The next one to give way.
    next: usize,
}

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            next: 0,
        }
    }
}

impl<T: Clone + PartialEq> Recent<T> {
    /// More than the different styles of a row, few enough to compare all.
    const KEPT: usize = 8;

    fn share(&mut self, value: &T) -> Rc<T> {
        if let Some(known) = self.values.iter().find(|known| ***known == *value) {
            return known.clone();
        }
        let new = Rc::new(value.clone());
        match self.values.get_mut(self.next) {
            Some(oldest) => *oldest = new.clone(),
            None => self.values.push(new.clone()),
        }
        self.next = (self.next + 1) % Self::KEPT;
        new
    }
}

/// Splits the time of a layout into [`LayoutParts`].
pub(crate) struct PartClock {
    since: crate::time::Instant,
    parts: LayoutParts,
}

impl PartClock {
    pub(crate) fn start() -> Self {
        Self {
            since: crate::time::Instant::now(),
            parts: LayoutParts::default(),
        }
    }

    /// The time since the last call was of this part.
    pub(crate) fn end(&mut self, part: impl FnOnce(&mut LayoutParts) -> &mut f64) {
        let now = crate::time::Instant::now();
        *part(&mut self.parts) += now.duration_since(self.since).as_secs_f64() * 1000.0;
        self.since = now;
    }

    pub(crate) fn parts(&self) -> LayoutParts {
        self.parts
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
/// Outcome of the layout stabilization loop for one pass.
pub struct LayoutStabilization {
    /// Number of layout solves performed.
    pub solves: usize,
    /// Whether the layout converged before the pass limit.
    pub converged: bool,
    /// Failure reason when the layout did not converge or failed.
    pub failure: Option<LayoutFailure>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Reason the layout did not stabilize.
pub enum LayoutFailure {
    /// The layout computation failed.
    Computation,
    /// The pass limit was reached before the layout converged.
    PassLimit,
}

/// Optional cache key (caller key, metrics epoch) and the measuring closure.
struct HeightMeasure(Option<(u64, u64)>, Box<dyn Fn(f32) -> f32>);
impl std::fmt::Debug for HeightMeasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HeightMeasure")
    }
}

/// Intrinsic text content, optionally following a fixed-height control body.
#[derive(Debug, Clone, PartialEq)]
pub struct TextMeasure {
    /// Text to measure.
    pub text: String,
    /// Font size in dp.
    pub size_dp: u32,
    /// Type style weight; `0` is the theme weight.
    pub weight: u16,
    /// Line height in dp.
    pub line_height: f32,
    /// Horizontal padding added around the text, in dp.
    pub horizontal_padding: f32,
    /// Fixed height of the control body, in dp; `0` when the height comes from the text.
    pub fixed_height: f32,
    /// Italic, hyphenation, balanced lines and a line limit;
    /// [`TextMeasureWrap::PLAIN`] for the plain wrap.
    pub wrap: TextMeasureWrap,
}

/// Wrapping of a [`TextMeasure`] beyond the plain wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextMeasureWrap {
    /// Wrap with [`crate::text::layout::wrap_lines_with`] and these options
    /// (italic widths, OpenType features and variation axes, hyphenation,
    /// balance); `None` is the plain wrap.
    pub options: Option<crate::text::layout::WrapOptions>,
    /// At most this many lines count toward the height (CSS `line-clamp`).
    pub max_lines: Option<usize>,
}

impl TextMeasureWrap {
    /// The plain wrap, without a line limit.
    pub const PLAIN: Self = Self {
        options: None,
        max_lines: None,
    };
}

impl Default for LayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutEngine {
    /// Creates an empty layout engine with its own tree.
    pub fn new() -> Self {
        static NEXT_ENGINE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: NEXT_ENGINE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            reduced_motion: None,
            stabilization: LayoutStabilization::default(),
            last_layout_ms: 0.0,
            last_layout_parts: LayoutParts::default(),
            styles: Default::default(),
            contexts: Default::default(),
            embedded: Vec::new(),
            geometry: LayoutBoxes::default(),
            collected: None,
            still_contents: 0,
            tree: LayoutTree::new(),
            last_computed: None,
            layout_dirty: true,
            safe_area: [0.0; 4],
            covers_safe_area: false,
            keyboard_inset: 0.0,
            keyboard_peak: (0.0, (0, 0)),
            env_marks: std::cell::RefCell::new(Vec::new()),
            measures: Rc::new(RefCell::new(Measures::default())),
            slots: Vec::new(),
            order: Default::default(),
            passed: Vec::new(),
            claimed: Vec::new(),
            handed_back: 0,
            asked_twice: false,
            next_serial: 0,
            slot_of: NodeMap::default(),
            in_pass: false,
            metrics: None,
            metrics_epoch: 0,
            retention: true,
            font_revision: crate::text::layout::TextLayout::font_revision(),
            retrying: false,
            pass_id: 0,
            reported: LayoutStats::default(),
            stats: LayoutStats::default(),
            painted: std::cell::Cell::new(0),
            painted_dirty: std::cell::Cell::new(0),
            last_frame: None,
            motion_pushed: None,
        }
    }

    /// Remembers the root of a layout that just converged.
    pub fn record_frame(&mut self, root: NodeId, ctx: &CssContext) {
        self.last_frame = Some((root, *ctx));
    }

    /// The root of the previous layout, when it is still valid for a
    /// frame of `width` x `height` under `ctx`: nothing was claimed, changed
    /// or solved since, the fonts are the same and the context is equal. A
    /// paint-only frame may then skip layout entirely (the caller must also
    /// know the widget tree is clean). Counts the reuse.
    pub fn reuse_frame(&mut self, ctx: &CssContext, width: f32, height: f32) -> Option<NodeId> {
        let (root, last_ctx) = self.last_frame?;
        let key = (root, (width * 100.0) as u32, (height * 100.0) as u32);
        if self.in_pass
            || !self.retention
            || self.layout_dirty
            || self.last_computed != Some(key)
            || last_ctx != *ctx
            || self.font_revision != crate::text::layout::TextLayout::font_revision()
        {
            return None;
        }
        self.stats.frames_reused += 1;
        Some(root)
    }

    /// The reduced-motion policy must be pushed to the tree: it changed,
    /// or widgets were created since the last push. Records the push.
    pub fn motion_push_needed(&mut self, reduced: bool) -> bool {
        let now = (reduced, crate::core::widget::WidgetId::allocated());
        if self.motion_pushed == Some(now) {
            return false;
        }
        self.motion_pushed = Some(now);
        true
    }

    /// Turns node retention off (`false`) to rebuild the whole tree every pass, the
    /// behaviour of the engine before retention existed. For regression comparisons and measurements only.
    pub fn set_retention(&mut self, retained: bool) {
        self.retention = retained;
    }

    /// The text direction of the frame. In RTL every row the
    /// widgets build runs from the right and `start`/`end` sides swap,
    /// with no code in the widgets (a box can still set its own direction).
    /// Nodes made from a [`CssContext`] set it from `ctx.is_rtl()`, so the
    /// frame follows the context the widgets lay out with. A change relays
    /// out the whole tree.
    pub fn set_direction(&mut self, rtl: bool) {
        let direction = if rtl {
            iron_layout::Direction::Rtl
        } else {
            iron_layout::Direction::Ltr
        };
        if self.tree.root_direction() != direction {
            self.tree.set_root_direction(direction);
            self.last_computed = None;
            self.layout_dirty = true;
        }
    }

    /// Explicitly marks the layout as needing recomputation.
    pub fn mark_dirty(&mut self) {
        self.layout_dirty = true;
    }

    /// Areas of the window the system draws over (status bar, gesture
    /// bar, camera cutout), in dp as `[top, right, bottom, left]`. The root is
    /// laid out inside them: offset by top-left, `width - left - right` wide.
    /// Negative or non-finite values count as zero. A change relays out.
    pub fn set_safe_area(&mut self, insets: [f32; 4]) {
        let insets = insets.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
        if insets != self.safe_area {
            self.safe_area = insets;
            self.layout_dirty = true;
        }
    }

    /// Lays the root out over the whole window, under the system areas: its
    /// widgets keep clear of them by themselves, with
    /// `env(safe-area-inset-*)`. A change relays out.
    pub fn set_covers_safe_area(&mut self, covers: bool) {
        if covers != self.covers_safe_area {
            self.covers_safe_area = covers;
            self.layout_dirty = true;
        }
    }

    /// See [`set_covers_safe_area`](Self::set_covers_safe_area).
    pub fn covers_safe_area(&self) -> bool {
        self.covers_safe_area
    }

    /// The areas set by [`set_safe_area`](Self::set_safe_area).
    pub fn safe_area(&self) -> [f32; 4] {
        self.safe_area
    }

    /// Height in dp of the on-screen keyboard (IME) over the bottom of
    /// the window, measured from the window edge (it covers the gesture bar
    /// too); 0 when hidden. The root is not laid out clear of it: widgets that
    /// must stay above it read it at every layout ([`keyboard_inset`](Self::keyboard_inset)),
    /// as Compose `imePadding`, so the keyboard moves them without a rebuild.
    /// Negative or non-finite values count as zero. A change relays out.
    pub fn set_keyboard_inset(&mut self, height: f32) {
        let height = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        if height != self.keyboard_inset {
            self.keyboard_inset = height;
            self.keyboard_peak.0 = self.keyboard_peak.0.max(height);
            self.layout_dirty = true;
        }
    }

    /// The environment for a viewport of `width` x `height` dp: the
    /// safe areas, the keyboard height and its height when shown (the
    /// tallest since the viewport last changed size: a rotation forgets it).
    /// [`render_widget_tree`](crate::core::widget::render_widget_tree) puts
    /// it in the [`CssContext`] of every frame.
    pub fn css_env(&mut self, width: f32, height: f32) -> crate::css::values::CssEnv {
        let size = ((width * 64.0) as u32, (height * 64.0) as u32);
        if self.keyboard_peak.1 != size {
            self.keyboard_peak = (self.keyboard_inset, size);
        }
        crate::css::values::CssEnv::new(self.safe_area, self.keyboard_inset)
            .with_keyboard_shown_height(self.keyboard_peak.0)
    }

    /// Whether the environment was read since the slot cursor was
    /// `start` in this pass (see [`slot_cursor`](Self::slot_cursor)).
    /// Unknown starts answer `true` (the safe side: lay out again).
    pub fn env_read_since(&self, start: usize) -> bool {
        self.env_marks
            .borrow()
            .get(start)
            .is_none_or(|mark| *mark == u64::MAX || crate::css::values::env_reads() != *mark)
    }

    /// The keyboard height set by [`set_keyboard_inset`](Self::set_keyboard_inset).
    pub fn keyboard_inset(&self) -> f32 {
        self.keyboard_inset
    }

    /// Cumulative counters of this engine.
    pub fn stats(&self) -> LayoutStats {
        LayoutStats {
            nodes_painted: self.painted.get(),
            nodes_paint_dirty: self.painted_dirty.get(),
            ..self.stats
        }
    }

    /// Layout passes started so far (`begin_pass`). A paint cache keys on it: a
    /// new pass may have changed the internal state of any widget.
    pub fn pass_count(&self) -> u64 {
        self.stats.passes
    }

    /// Identity of this engine; retained-layout memos are only valid for the engine
    /// that recorded them.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Work done since the previous call, for hosts that feed diagnostics.
    pub fn take_stats_delta(&mut self) -> LayoutStats {
        let now = self.stats();
        let delta = now.since(self.reported);
        self.reported = now;
        delta
    }

    /// Records one widget visited by the paint traversal; `dirty` when its paint
    /// or text flag was set.
    pub fn note_painted(&self, dirty: bool) {
        self.painted.set(self.painted.get().saturating_add(1));
        if dirty {
            self.painted_dirty
                .set(self.painted_dirty.get().saturating_add(1));
        }
    }

    /// The counts of [`note_painted`](Self::note_painted), to put back after
    /// a painting that is not the app's.
    #[cfg(feature = "inspector")]
    pub(crate) fn painted_counts(&self) -> (u64, u64) {
        (self.painted.get(), self.painted_dirty.get())
    }

    #[cfg(feature = "inspector")]
    pub(crate) fn set_painted_counts(&self, (painted, dirty): (u64, u64)) {
        self.painted.set(painted);
        self.painted_dirty.set(dirty);
    }

    /// Starts a retained layout pass. Every node requested until the next
    /// [`LayoutEngine::compute_layout`] is matched, in creation order, with the
    /// node of the previous pass. `metrics` invalidates keyed measures when the
    /// text scale or density changes.
    pub fn begin_pass(&mut self, metrics: Option<crate::core::metrics::UiMetrics>) {
        if !self.retention {
            self.clear();
        }
        if metrics != self.metrics {
            self.metrics = metrics;
            self.metrics_epoch += 1;
        }
        self.sync_font_revision();
        self.in_pass = true;
        self.order.rewind();
        self.passed.clear();
        self.claimed.clear();
        self.handed_back = 0;
        self.asked_twice = false;
        self.env_marks.borrow_mut().clear();
        self.pass_id += 1;
        self.stats.passes += 1;
    }

    /// Measured sizes depend on the fonts: when the font configuration changed since
    /// they were computed, every measured node is asked again. Returns whether it did.
    fn sync_font_revision(&mut self) -> bool {
        let revision = crate::text::layout::TextLayout::font_revision();
        if revision == self.font_revision {
            return false;
        }
        self.font_revision = revision;
        self.measures.borrow_mut().memo.clear();
        for slot in self.slots.iter().flatten() {
            if slot.has_context {
                let _ = self.tree.mark_dirty(slot.node);
            }
        }
        self.last_computed = None;
        self.layout_dirty = true;
        true
    }

    /// Number of retained nodes claimed so far in the current pass.
    pub fn slot_cursor(&self) -> usize {
        // The first ask at a cursor (the outermost widget starting
        // there) marks the environment reads, see `env_read_since`.
        let cursor = self.passed.len();
        let mut marks = self.env_marks.borrow_mut();
        if marks.len() <= cursor {
            marks.resize(cursor + 1, u64::MAX);
        }
        if let Some(mark) = marks.get_mut(cursor).filter(|m| **m == u64::MAX) {
            *mark = crate::css::values::env_reads();
        }
        cursor
    }

    pub(crate) fn note_boxes_moved(&mut self) {
        self.stats.boxes_moved += 1;
    }

    /// A widget that scrolls its content
    /// ([`Widget::scroll_marks`](crate::core::widget::Widget::scroll_marks))
    /// found it unchanged since the last layout, so its boxes only moved.
    /// Called from its `layout`.
    pub fn note_still_content(&mut self) {
        self.still_contents = self.still_contents.saturating_add(1);
    }

    /// Subtrees whose nodes came back in this pass without asking them.
    pub(crate) fn subtrees_handed_back(&self) -> u32 {
        self.handed_back
    }

    /// Whether `node` is the root of a subtree handed back in the last pass,
    /// in which nothing changed size or place since `run`
    /// ([`solver_run`](Self::solver_run)), and `ask` once said that its place
    /// makes no difference to it. The answer is kept until the subtree is
    /// laid out again or the solver changes something in it (a container
    /// starts to scroll when it is made smaller).
    pub(crate) fn left_alone(&mut self, node: NodeId, run: u32, ask: impl Fn() -> bool) -> bool {
        let Some(at) = self.slot_of.get(&node).copied() else {
            return false;
        };
        let pass = self.pass_id;
        let Some(slot) = self.slot(at).filter(|slot| slot.handed_back == pass) else {
            return false;
        };
        if self.tree.changed_inside_since(node, run) != Ok(false) {
            return false;
        }
        let serial = slot.serial;
        let kept = (slot.placeless)
            .is_some_and(|(of, at)| of == serial && !self.changed_inside_since(node, at));
        if kept {
            debug_assert!(
                ask(),
                "iron: a subtree that was not laid out again now says that its place matters to it"
            );
            return true;
        }
        let placeless = ask();
        let now = self.solver_run();
        if let Some(slot) = self.slot_mut(at) {
            slot.placeless = placeless.then_some((serial, now));
        }
        placeless
    }

    /// How many times the solver ran.
    pub(crate) fn solver_run(&self) -> u32 {
        self.tree.layout_run()
    }

    pub(crate) fn changed_inside_since(&self, node: NodeId, run: u32) -> bool {
        self.tree.changed_inside_since(node, run) != Ok(false)
    }

    /// Retained nodes alive between passes.
    pub fn retained_nodes(&self) -> usize {
        self.slot_of.len()
    }

    /// Live nodes in the tree, retained or not.
    pub fn node_count(&self) -> usize {
        self.tree.len()
    }

    fn slot(&self, at: u32) -> Option<&Slot> {
        self.slots.get(at as usize)?.as_ref()
    }

    fn slot_mut(&mut self, at: u32) -> Option<&mut Slot> {
        self.slots.get_mut(at as usize)?.as_mut()
    }

    /// The nodes claimed since `start` (a [`slot_cursor`](Self::slot_cursor)
    /// read before a widget's layout), to hand back with
    /// [`reuse_span`](Self::reuse_span) without asking that widget again.
    /// `None` when nothing was claimed.
    pub fn span_since(&self, start: usize) -> Option<SlotSpan> {
        let first = (*self.passed.get(start)?)?;
        let last = (*self.passed.last()?)?;
        let end = self.slot(last)?;
        Some(SlotSpan {
            first,
            last,
            count: self.passed.len() - start,
            node: end.node,
            serials: (self.slot(first)?.serial, end.serial),
        })
    }

    /// Whether the nodes of `span` are still the ones recorded and ahead of
    /// the cursor.
    fn span_waits(&mut self, span: &SlotSpan) -> bool {
        let pass = self.pass_id;
        let (Some(first), Some(last)) = (self.slot(span.first), self.slot(span.last)) else {
            return false;
        };
        let same = (first.serial, last.serial) == span.serials && last.node == span.node;
        if same && first.passed == pass {
            self.asked_twice = true;
        }
        same && self.in_pass && !self.asked_twice
    }

    /// Hands back the nodes of `span` without asking the widgets below them
    /// again, wherever in the order they are. Valid only inside a pass, once,
    /// and while no other widget claimed the first or the last of them;
    /// returns whether it happened (otherwise the caller lays the subtree
    /// out).
    pub fn reuse_span(&mut self, span: &SlotSpan) -> bool {
        if !self.span_waits(span) {
            return false;
        }
        self.order.bring(span.first, span.last);
        self.order.pass(span.last);
        let pass = self.pass_id;
        if let Some(first) = self.slot_mut(span.first) {
            first.passed = pass;
        }
        if let Some(last) = self.slot_mut(span.last) {
            last.handed_back = pass;
        }
        self.handed_back += 1;
        let end = self.passed.len() + span.count;
        self.passed.push(Some(span.first));
        self.passed.resize(end.max(self.passed.len()), None);
        if let Some(last) = self.passed.last_mut() {
            *last = Some(span.last);
        }
        self.stats.nodes_skipped += span.count as u64;
        self.stats.subtrees_reused += 1;
        true
    }

    /// [`reuse_span`](Self::reuse_span) only when the nodes are the next
    /// ones, for a widget that recalls its own layout: a container puts them
    /// there ([`begin_child`](Self::begin_child)).
    pub(crate) fn reuse_span_here(&mut self, span: &SlotSpan) -> bool {
        self.span_waits(span) && self.order.cursor() == span.first && self.reuse_span(span)
    }

    /// Starts the layout of a child that must be asked: it claims the nodes
    /// of `own` first (the ones it had, or those of a child that is gone)
    /// and new ones after them, never the nodes of its siblings. Close it
    /// with [`end_child`](Self::end_child).
    pub(crate) fn begin_child(&mut self, own: Option<&SlotSpan>) -> Option<ChildFence> {
        let own = own.filter(|span| self.span_waits(span));
        if !self.in_pass || self.asked_twice {
            return None;
        }
        if let Some(span) = own {
            self.order.bring(span.first, span.last);
        }
        let fence = self.order.fence(own.map(|span| span.last));
        if self.slots.len() <= fence as usize {
            self.slots.resize_with(fence as usize + 1, || None);
        }
        Some(ChildFence(fence))
    }

    /// Ends what [`begin_child`](Self::begin_child) started.
    pub(crate) fn end_child(&mut self, fence: Option<ChildFence>) {
        if let Some(ChildFence(fence)) = fence {
            self.order.open(fence);
        }
    }

    /// The nodes of a child that is gone and that no new child took: out of
    /// the way of what comes next.
    pub(crate) fn retire_span(&mut self, span: &SlotSpan) {
        if self.span_waits(span) {
            self.order.retire(span.first, span.last);
        }
    }

    fn claim(&mut self, style: LayoutStyle, grid: Option<GridTemplate>) -> NodeId {
        if !self.in_pass {
            self.layout_dirty = true;
            let node = self.tree.new_node(style);
            if grid.is_some() {
                let _ = self.tree.set_grid_template(node, grid);
            }
            return node;
        }
        self.stats.nodes_synced += 1;
        self.next_serial += 1;
        let (serial, pass) = (self.next_serial, self.pass_id);
        let at = self.order.cursor();
        if let Some(slot) = self.slots.get_mut(at as usize).and_then(Option::as_mut) {
            slot.desired = style;
            slot.grid = grid;
            slot.children.clear();
            slot.wants_context = false;
            slot.measure_changed = false;
            slot.passed = pass;
            slot.serial = serial;
            let node = slot.node;
            self.order.advance();
            self.passed.push(Some(at));
            self.claimed.push(at);
            self.stats.nodes_reused += 1;
            return node;
        }
        let node = self.tree.new_node(style);
        if grid.is_some() {
            let _ = self.tree.set_grid_template(node, grid.clone());
        }
        let at = self.order.insert();
        self.slot_of.insert(node, at);
        if self.slots.len() <= at as usize {
            self.slots.resize_with(at as usize + 1, || None);
        }
        if let Some(entry) = self.slots.get_mut(at as usize) {
            *entry = Some(Slot {
                node,
                desired: style,
                grid,
                children: Vec::new(),
                has_context: false,
                wants_context: false,
                measure_changed: false,
                relinked: false,
                passed: pass,
                serial,
                handed_back: 0,
                placeless: None,
            });
        }
        self.passed.push(Some(at));
        self.claimed.push(at);
        self.stats.nodes_created += 1;
        self.layout_dirty = true;
        node
    }

    /// The retained node `node` is, inside a pass.
    fn tracked(&mut self, node: NodeId) -> Option<&mut Slot> {
        if !self.in_pass {
            return None;
        }
        let at = self.slot_of.get(&node).copied()?;
        self.slot_mut(at)
    }

    fn tracked_ref(&self, node: NodeId) -> Option<&Slot> {
        if !self.in_pass {
            return None;
        }
        self.slot(self.slot_of.get(&node).copied()?)
    }

    /// Creates a new Flexbox node from a [`FlexDivStyle`].
    pub fn create_flex_node(
        &mut self,
        style: &FlexDivStyle,
        ctx: &CssContext,
    ) -> Result<NodeId, LayoutError> {
        self.set_direction(ctx.is_rtl());
        Ok(self.claim(style.to_layout_style(ctx), None))
    }

    /// `style`, in one piece with the other records that have the same.
    pub(crate) fn shared_style(&self, style: &FlexDivStyle) -> Rc<FlexDivStyle> {
        self.styles.borrow_mut().share(style)
    }

    /// `ctx`, in one piece with the other records that have the same.
    pub(crate) fn shared_context(&self, ctx: &CssContext) -> Rc<CssContext> {
        self.contexts.borrow_mut().share(ctx)
    }

    /// Creates a grid container node from a [`crate::css::GridStyle`].
    pub fn create_grid_node(&mut self, style: &crate::css::GridStyle, ctx: &CssContext) -> NodeId {
        self.set_direction(ctx.is_rtl());
        self.claim(style.to_layout_style(ctx), Some(style.to_template(ctx)))
    }

    /// Leaf node with a ready-made layout style.
    pub fn new_leaf_node(&mut self, style: LayoutStyle) -> NodeId {
        self.claim(style, None)
    }

    /// Node with children and a ready-made layout style.
    pub fn new_container_node(&mut self, style: LayoutStyle, children: &[NodeId]) -> NodeId {
        let node = self.new_leaf_node(style);
        let _ = self.set_children(node, children);
        node
    }

    /// Adds child nodes to a parent node.
    pub fn set_children(&mut self, parent: NodeId, children: &[NodeId]) -> Result<(), LayoutError> {
        if let Some(slot) = self.tracked(parent) {
            slot.children.clear();
            slot.children.extend_from_slice(children);
            return Ok(());
        }
        self.layout_dirty = true;
        self.tree.set_children(parent, children)
    }

    /// Replaces the style of a node already created in this pass (e.g. scroll margin).
    pub fn set_style(&mut self, node: NodeId, style: LayoutStyle) -> Result<(), LayoutError> {
        if let Some(slot) = self.tracked(node) {
            slot.desired = style;
            return Ok(());
        }
        let mut measures = self.measures.borrow_mut();
        measures.memo.remove(&node);
        if measures.widths.contains_key(&node) {
            measures.set_widths(node, &style);
        }
        drop(measures);
        self.layout_dirty = true;
        self.tree.set_style(node, style)
    }

    /// Replaces the tracks of a grid container (with `Display::Grid`).
    pub fn set_grid_template(
        &mut self,
        node: NodeId,
        template: Option<GridTemplate>,
    ) -> Result<(), LayoutError> {
        if let Some(slot) = self.tracked(node) {
            slot.grid = template;
            return Ok(());
        }
        self.layout_dirty = true;
        self.tree.set_grid_template(node, template)
    }

    /// Style the widget asked for on the node (the current pass's, not the committed one).
    pub fn node_style(&self, node: NodeId) -> Option<LayoutStyle> {
        match self.tracked_ref(node) {
            Some(slot) => Some(slot.desired),
            None => self.tree.style(node).ok(),
        }
    }

    /// Children the widget declared for the node in this pass (or the tree's outside a pass).
    pub fn node_children(&self, node: NodeId) -> Vec<NodeId> {
        match self.tracked_ref(node) {
            Some(slot) => slot.children.clone(),
            None => self.layout_children(node).to_vec(),
        }
    }

    /// Children of the node in the laid-out tree (empty for an unknown node).
    pub fn layout_children(&self, node: NodeId) -> &[NodeId] {
        self.tree.children(node).unwrap_or_default()
    }

    /// The `index`-th child of the node in the laid-out tree.
    pub fn child_at(&self, node: NodeId, index: usize) -> Option<NodeId> {
        self.layout_children(node).get(index).copied()
    }

    /// The computed box of a node, relative to its parent.
    pub fn node_layout(&self, node: NodeId) -> Option<Layout> {
        self.tree.layout(node).ok()
    }

    /// Writes into the tree only what differs from the retained one, releases the
    /// nodes no widget claimed this pass and closes the pass.
    fn sync_tree(&mut self) {
        let mut changed_any = false;
        let mut measures = self.measures.borrow_mut();
        // Unclaimed nodes go first, so no old link of theirs is in the way.
        while let Some(at) = self.order.release() {
            let Some(slot) = self.slots.get_mut(at as usize).and_then(Option::take) else {
                continue;
            };
            self.slot_of.remove(&slot.node);
            measures.forget(slot.node);
            let _ = self.tree.remove(slot.node);
            self.stats.nodes_removed += 1;
            changed_any = true;
        }
        // Children are written in two steps. Every node whose list
        // changed lets go of its old children first, and only then takes the
        // new ones. Written one node at a time over the old tree, a pass that
        // turns an old parent into the child of its old child looked like a
        // cycle and the link was refused, leaving the node empty for good.
        let claimed = std::mem::take(&mut self.claimed);
        for &at in &claimed {
            let Some(slot) = self.slots.get_mut(at as usize).and_then(Option::as_mut) else {
                continue;
            };
            slot.relinked = self.tree.children(slot.node).ok() != Some(slot.children.as_slice());
            if slot.relinked {
                let _ = self.tree.set_children(slot.node, &[]);
            }
        }
        for &at in &claimed {
            let slot = self.slots.get(at as usize).and_then(Option::as_ref);
            let Some(slot) = slot.filter(|slot| slot.relinked) else {
                continue;
            };
            if self.tree.set_children(slot.node, &slot.children).is_err() {
                // Now only a real cycle (or a dead node) is refused: a
                // widget put a node under itself.
                iron_engine_runtime::observe::record_fault(
                    "layout_cycle",
                    format!("node {:?} refused children {:?}", slot.node, slot.children),
                );
            }
        }
        for &at in &claimed {
            let Some(slot) = self.slots.get_mut(at as usize).and_then(Option::as_mut) else {
                continue;
            };
            let node = slot.node;
            let mut changed = false;
            if self.tree.style_is(node, &slot.desired) == Ok(false) {
                let _ = self.tree.set_style(node, slot.desired);
                measures.memo.remove(&node);
                changed = true;
            }
            if self.tree.grid_template(node).ok().flatten() != slot.grid.as_ref() {
                let _ = self.tree.set_grid_template(node, slot.grid.clone());
                changed = true;
            }
            if slot.relinked {
                changed = true;
            }
            if slot.measure_changed {
                changed = true;
            }
            if slot.has_context != slot.wants_context {
                measures.memo.remove(&node);
                let measure = slot.wants_context.then(|| measure_fn(&self.measures, node));
                let _ = self.tree.set_measure(node, measure);
                // No measure here reads the height it is given: a text and a
                // height measure answer a width from the width alone. Saying
                // so lets the tree skip "how wide at this height?".
                let _ = self
                    .tree
                    .set_measure_ignores_height(node, slot.wants_context);
                let baseline = slot
                    .wants_context
                    .then(|| baseline_fn(&self.measures, node));
                let _ = self.tree.set_baseline(node, baseline);
                if !slot.wants_context {
                    measures.forget(node);
                }
                slot.has_context = slot.wants_context;
                changed = true;
            }
            if slot.has_context {
                measures.set_widths(node, &slot.desired);
            }
            if changed {
                self.stats.nodes_changed += 1;
                changed_any = true;
            }
        }
        drop(measures);
        self.claimed = claimed;
        if changed_any {
            self.layout_dirty = true;
        }
        self.in_pass = false;
    }

    /// Lays out the whole tree from the root node.
    /// Avoids redundant recomputation when the layout is not dirty and the dimensions are identical.
    /// Only the dirty nodes (and their ancestors) are recomputed; the rest comes from the cache.
    pub fn compute_layout(
        &mut self,
        root: NodeId,
        available_width: f32,
        available_height: f32,
    ) -> Result<(), LayoutError> {
        if self.in_pass {
            self.sync_tree();
        }
        let key = (
            root,
            (available_width * 100.0) as u32,
            (available_height * 100.0) as u32,
        );
        if !self.layout_dirty && self.last_computed == Some(key) {
            self.stats.solves_skipped += 1;
            return Ok(());
        }
        // The tree knows which nodes it marked: no pass over every slot.
        let dirty = self.tree.dirty_count();
        let (calls, evals) = {
            let measures = self.measures.borrow();
            (measures.calls, measures.evals)
        };
        self.tree.compute_layout(
            root,
            Size::new(
                AvailableSpace::Definite(available_width),
                AvailableSpace::Definite(available_height),
            ),
        )?;
        if self.sync_font_revision() && !self.retrying {
            // A font appeared while shaping: the sizes just computed are stale.
            self.retrying = true;
            let result = self.compute_layout(root, available_width, available_height);
            self.retrying = false;
            return result;
        }
        let measures = self.measures.borrow();
        self.stats.solves += 1;
        self.stats.nodes_laid_out += dirty as u64;
        self.stats.measure_calls += measures.calls.saturating_sub(calls);
        self.stats.measure_evals += measures.evals.saturating_sub(evals);
        drop(measures);
        self.last_computed = Some(key);
        self.layout_dirty = false;
        Ok(())
    }

    /// Gets the computed geometry of a node.
    pub fn get_layout_rect(&self, node: NodeId, origin: Point) -> Option<LayoutRect> {
        let layout = self.tree.layout(node).ok()?;
        Some(LayoutRect::new(
            origin.x + layout.x,
            origin.y + layout.y,
            layout.width,
            layout.height,
        ))
    }

    /// Registers width-dependent text measurement without exposing widget internals.
    /// The measure is compared with the retained one: an unchanged text keeps the
    /// node (and its cache) clean.
    pub fn create_text_node(
        &mut self,
        style: &FlexDivStyle,
        ctx: &CssContext,
        measure: TextMeasure,
    ) -> Result<NodeId, LayoutError> {
        let node = self.create_flex_node(style, ctx)?;
        #[cfg(feature = "inspector")]
        crate::core::widget::timing::owns(node);
        let mut measures = self.measures.borrow_mut();
        let differs =
            measures.text.get(&node) != Some(&measure) || measures.height.contains_key(&node);
        if differs {
            measures.height.remove(&node);
            measures.memo.remove(&node);
            measures.text.insert(node, measure);
            drop(measures);
            if let Some(slot) = self.tracked(node) {
                slot.measure_changed = true;
                self.tree.mark_dirty(node)?;
                self.layout_dirty = true;
            }
        } else {
            drop(measures);
        }
        self.enable_context(node)?;
        Ok(node)
    }

    /// The tree only measures leaves that carry a measure function.
    fn enable_context(&mut self, node: NodeId) -> Result<(), LayoutError> {
        match self.tracked(node) {
            Some(slot) => slot.wants_context = true,
            None => {
                if let Ok(style) = self.tree.style(node) {
                    self.measures.borrow_mut().set_widths(node, &style);
                }
                self.tree
                    .set_measure(node, Some(measure_fn(&self.measures, node)))?;
                self.tree
                    .set_baseline(node, Some(baseline_fn(&self.measures, node)))?;
            }
        }
        Ok(())
    }

    /// Clears layout nodes and their intrinsic measurement data together,
    /// including the nodes retained between passes.
    pub fn clear(&mut self) {
        let scale = self.tree.point_scale_factor();
        let direction = self.tree.root_direction();
        self.tree = LayoutTree::new();
        self.tree.set_point_scale_factor(scale);
        self.tree.set_root_direction(direction);
        *self.measures.borrow_mut() = Measures::default();
        self.slots.clear();
        self.slot_of.clear();
        self.order = Default::default();
        self.passed.clear();
        self.claimed.clear();
        self.in_pass = false;
        self.last_computed = None;
        self.layout_dirty = true;
    }

    /// Intrinsic height from allocated logical width, evaluated inside the
    /// layout's measurement pass. The callback must be pure and must not perform I/O.
    /// Its storage is released with `clear`; no second frame is required.
    ///
    /// The closure cannot be compared, so the node is treated as changed in
    /// every pass. Prefer [`LayoutEngine::create_keyed_height_node`].
    pub fn create_height_measured_node(
        &mut self,
        style: &FlexDivStyle,
        ctx: &CssContext,
        measure: impl Fn(f32) -> f32 + 'static,
    ) -> Result<NodeId, LayoutError> {
        let node = self.create_flex_node(style, ctx)?;
        #[cfg(feature = "inspector")]
        crate::core::widget::timing::owns(node);
        {
            let mut measures = self.measures.borrow_mut();
            measures.memo.remove(&node);
            measures.text.remove(&node);
            measures
                .height
                .insert(node, HeightMeasure(None, Box::new(measure)));
        }
        if let Some(slot) = self.tracked(node) {
            slot.measure_changed = true;
            self.tree.mark_dirty(node)?;
            self.layout_dirty = true;
        }
        self.enable_context(node)?;
        Ok(node)
    }

    /// Like [`LayoutEngine::create_height_measured_node`], but `key` must change
    /// whenever anything the closure captures changes (hash every input except
    /// the UI metrics, which the engine tracks itself). While the key is the
    /// same as in the previous pass, `make` is not even called and the node
    /// stays clean.
    pub fn create_keyed_height_node<F>(
        &mut self,
        style: &FlexDivStyle,
        ctx: &CssContext,
        key: u64,
        make: impl FnOnce() -> F,
    ) -> Result<NodeId, LayoutError>
    where
        F: Fn(f32) -> f32 + 'static,
    {
        let node = self.create_flex_node(style, ctx)?;
        #[cfg(feature = "inspector")]
        crate::core::widget::timing::owns(node);
        let full_key = Some((key, self.metrics_epoch));
        let unchanged = self.tracked(node).is_some()
            && self
                .measures
                .borrow()
                .height
                .get(&node)
                .is_some_and(|m| m.0.is_some() && m.0 == full_key);
        if !unchanged {
            {
                let mut measures = self.measures.borrow_mut();
                measures.text.remove(&node);
                measures.memo.remove(&node);
                measures
                    .height
                    .insert(node, HeightMeasure(full_key, Box::new(make())));
            }
            if let Some(slot) = self.tracked(node) {
                slot.measure_changed = true;
                self.tree.mark_dirty(node)?;
                self.layout_dirty = true;
            }
        }
        self.enable_context(node)?;
        Ok(node)
    }

    /// A valid leaf node with the default style (inside a pass, a retained one).
    pub fn fallback_leaf_node(&mut self) -> NodeId {
        self.claim(LayoutStyle::default(), None)
    }
}

/// Stable 64-bit key of the inputs a height-measure closure captures, for
/// [`LayoutEngine::create_keyed_height_node`]. Deterministic within a process.
pub fn layout_key(inputs: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    inputs.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine lays out with `iron-layout`: its node ids and
    /// boxes are the new engine's, and a leaf asked again after `clear` is
    /// valid.
    #[test]
    fn the_engine_lays_out_with_iron_layout() -> Result<(), LayoutError> {
        let mut engine = LayoutEngine::new();
        let ctx = CssContext::new(400.0, 300.0);
        let leaf = engine.fallback_leaf_node();
        engine.clear();
        assert!(
            engine.node_layout(leaf).is_none(),
            "clear drops the old nodes"
        );
        let child = engine.create_flex_node(
            &FlexDivStyle::col()
                .with_width(crate::css::values::CssValue::Dp(50.0))
                .with_height(crate::css::values::CssValue::Dp(20.0)),
            &ctx,
        )?;
        let root = engine.create_flex_node(
            &FlexDivStyle::center()
                .with_width(crate::css::values::CssValue::Dp(400.0))
                .with_height(crate::css::values::CssValue::Dp(300.0)),
            &ctx,
        )?;
        engine.set_children(root, &[child])?;
        engine.compute_layout(root, 400.0, 300.0)?;
        let layout: Option<iron_layout::Layout> = engine.node_layout(child);
        assert_eq!(
            layout.map(|l| [l.x, l.width, l.height]),
            Some([175.0, 50.0, 20.0])
        );
        assert_eq!(engine.child_at(root, 0), Some(child));
        Ok(())
    }

    /// A pass may turn a parent of the last pass into the child of
    /// its old child (a page whose widgets claim slots in another order:
    /// one creates its node after its children, the next before them).
    /// Written slot by slot over the old tree, the new link looked like a
    /// cycle, was refused in silence, and the node stayed with no children
    /// (the empty example card after a page switch in the gallery).
    #[test]
    fn a_pass_that_swaps_a_parent_and_its_child_links_them() -> Result<(), LayoutError> {
        let (mut engine, ctx) = (LayoutEngine::new(), CssContext::new(400.0, 300.0));
        let sized = FlexDivStyle::col()
            .with_width(crate::css::values::CssValue::Dp(50.0))
            .with_height(crate::css::values::CssValue::Dp(20.0));
        // Pass 1: the child is claimed first (slot 0), its parent after.
        engine.begin_pass(None);
        let a = engine.create_flex_node(&sized, &ctx)?;
        let b = engine.create_flex_node(&FlexDivStyle::col(), &ctx)?;
        engine.set_children(b, &[a])?;
        engine.compute_layout(b, 400.0, 300.0)?;
        assert_eq!(engine.child_at(b, 0), Some(a));
        // Pass 2: the parent is claimed first, so slot 0's node (`a`) is
        // now the parent of slot 1's (`b`).
        engine.begin_pass(None);
        let parent = engine.create_flex_node(&FlexDivStyle::col(), &ctx)?;
        let child = engine.create_flex_node(&sized, &ctx)?;
        assert_eq!((parent, child), (a, b), "the slots keep their nodes");
        engine.set_children(parent, &[child])?;
        engine.compute_layout(parent, 400.0, 300.0)?;
        assert_eq!(engine.child_at(parent, 0), Some(child));
        assert_eq!(
            engine
                .get_layout_rect(parent, Point { x: 0.0, y: 0.0 })
                .map(|r| r.height),
            Some(20.0),
            "the parent holds its child"
        );
        Ok(())
    }

    fn text(text: &str) -> TextMeasure {
        TextMeasure {
            wrap: TextMeasureWrap::PLAIN,
            text: text.to_owned(),
            size_dp: 16,
            weight: 0,
            line_height: 24.0,
            horizontal_padding: 0.0,
            fixed_height: 0.0,
        }
    }

    /// `texts.len()` text leaves under one column, built the way a widget tree does.
    fn column(
        engine: &mut LayoutEngine,
        ctx: &CssContext,
        texts: &[&str],
    ) -> Result<NodeId, LayoutError> {
        engine.begin_pass(None);
        let mut leaves = Vec::new();
        for item in texts {
            leaves.push(engine.create_text_node(&FlexDivStyle::col(), ctx, text(item))?);
        }
        let root = engine.create_flex_node(&FlexDivStyle::col(), ctx)?;
        engine.set_children(root, &leaves)?;
        engine.compute_layout(root, 400.0, 300.0)?;
        Ok(root)
    }

    #[test]
    fn a_second_pass_with_the_same_tree_writes_and_solves_nothing() -> Result<(), LayoutError> {
        let (mut engine, ctx) = (LayoutEngine::new(), CssContext::new(400.0, 300.0));
        let first = column(&mut engine, &ctx, &["a", "b", "c"])?;
        let before = engine.stats();
        let second = column(&mut engine, &ctx, &["a", "b", "c"])?;
        let spent = engine.stats().since(before);
        assert_eq!(first, second, "the same node ids come back");
        assert_eq!((spent.solves, spent.solves_skipped), (0, 1));
        assert_eq!((spent.nodes_changed, spent.nodes_created), (0, 0));
        assert_eq!(spent.nodes_reused, 4);
        Ok(())
    }

    #[test]
    fn one_changed_text_dirties_its_leaf_and_the_root_only() -> Result<(), LayoutError> {
        let (mut engine, ctx) = (LayoutEngine::new(), CssContext::new(400.0, 300.0));
        column(&mut engine, &ctx, &["a", "b", "c", "d", "e"])?;
        let before = engine.stats();
        column(&mut engine, &ctx, &["a", "b", "longer", "d", "e"])?;
        let spent = engine.stats().since(before);
        assert_eq!(spent.solves, 1);
        assert_eq!(spent.nodes_laid_out, 2, "{spent:?}");
        assert_eq!(spent.nodes_changed, 1);
        assert!(spent.measure_evals <= 12, "{spent:?}");
        Ok(())
    }

    #[test]
    fn a_smaller_tree_releases_its_nodes_and_a_larger_one_creates_them() -> Result<(), LayoutError>
    {
        let (mut engine, ctx) = (LayoutEngine::new(), CssContext::new(400.0, 300.0));
        column(&mut engine, &ctx, &["a", "b", "c", "d"])?;
        assert_eq!(engine.retained_nodes(), 5);
        let before = engine.stats();
        let root = column(&mut engine, &ctx, &["a", "b"])?;
        assert_eq!(engine.retained_nodes(), 3);
        assert_eq!(engine.stats().since(before).nodes_removed, 2);
        assert_eq!(engine.node_children(root).len(), 2);
        column(&mut engine, &ctx, &["a", "b", "c"])?;
        assert_eq!(engine.retained_nodes(), 4);
        Ok(())
    }

    #[test]
    fn keyed_height_nodes_keep_their_node_clean_while_the_key_holds() -> Result<(), LayoutError> {
        let (mut engine, ctx) = (LayoutEngine::new(), CssContext::new(400.0, 300.0));
        let run = |engine: &mut LayoutEngine, key: u64| -> Result<u64, LayoutError> {
            engine.begin_pass(None);
            let leaf = engine.create_keyed_height_node(&FlexDivStyle::col(), &ctx, key, || {
                move |_width| 10.0 + key as f32
            })?;
            engine.compute_layout(leaf, 400.0, 300.0)?;
            Ok(engine.stats().nodes_changed)
        };
        let first = run(&mut engine, 1)?;
        assert_eq!(run(&mut engine, 1)?, first, "same key: nothing changed");
        assert_eq!(
            run(&mut engine, 2)?,
            first + 1,
            "new key: the measure changed"
        );
        Ok(())
    }

    #[test]
    fn equal_styles_are_kept_once_and_only_the_last_few() {
        let engine = LayoutEngine::new();
        let style = |width: f32| FlexDivStyle {
            width: crate::css::values::CssValue::Dp(width),
            ..FlexDivStyle::col()
        };
        let first = engine.shared_style(&style(0.0));
        assert!(Rc::ptr_eq(&first, &engine.shared_style(&style(0.0))));
        for width in 1..20 {
            assert_eq!(
                *engine.shared_style(&style(width as f32)),
                style(width as f32)
            );
        }
        assert_eq!(engine.styles.borrow().values.len(), 8);
        let again = engine.shared_style(&style(0.0));
        assert!(!Rc::ptr_eq(&first, &again) && first == again);
    }

    #[test]
    fn retention_off_rebuilds_the_tree_every_pass() -> Result<(), LayoutError> {
        let (mut engine, ctx) = (LayoutEngine::new(), CssContext::new(400.0, 300.0));
        engine.set_retention(false);
        column(&mut engine, &ctx, &["a", "b"])?;
        let before = engine.stats();
        column(&mut engine, &ctx, &["a", "b"])?;
        let spent = engine.stats().since(before);
        assert_eq!(
            (spent.nodes_created, spent.nodes_reused, spent.solves),
            (3, 0, 1)
        );
        Ok(())
    }
}
