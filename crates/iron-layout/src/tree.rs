//! The node tree: an arena of nodes with generational ids, so an id of a
//! removed node never reaches the node that reuses its slot.

use crate::stored_style::{NodeStyle, StyleCore, StylePools};
use crate::style::Style;

/// Identifies a node of a [`LayoutTree`]. Copyable and cheap; an id of a
/// removed node is rejected with [`LayoutError::InvalidNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

impl NodeId {
    /// An id that names no node of any tree: every operation on it answers
    /// [`LayoutError::InvalidNode`]. For callers that must return an id
    /// before they have a tree (stubs, test doubles).
    pub const PLACEHOLDER: Self = Self {
        index: u32::MAX,
        generation: u32::MAX,
    };

    /// The slot index (stable while the node lives); for debugging and maps.
    pub fn index(self) -> u32 {
        self.index
    }
}

/// Errors of tree operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LayoutError {
    /// The id does not name a live node of this tree.
    InvalidNode,
    /// The change would make a node its own ancestor.
    Cycle,
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidNode => "invalid layout node id",
            Self::Cycle => "a layout node cannot be its own ancestor",
        })
    }
}

impl std::error::Error for LayoutError {}

/// Computed box of a node, relative to its parent's border box.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Layout {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Border-box width.
    pub width: f32,
    /// Border-box height.
    pub height: f32,
}

/// The four sides of a box, in points.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EdgeSizes {
    /// Left side.
    pub left: f32,
    /// Top side.
    pub top: f32,
    /// Right side.
    pub right: f32,
    /// Bottom side.
    pub bottom: f32,
}

impl EdgeSizes {
    /// Left plus right.
    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    /// Top plus bottom.
    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }
}

impl EdgeSizes {
    /// The four physical sides, each from `side`.
    fn from_sides(side: impl Fn(crate::PhysicalEdge) -> f32) -> Self {
        use crate::PhysicalEdge::{Bottom, Left, Right, Top};
        Self {
            left: side(Left),
            top: side(Top),
            right: side(Right),
            bottom: side(Bottom),
        }
    }
}

/// The margin, border and padding of a node as the last layout used them:
/// in points, on physical sides (`start` and `end` already placed by the
/// direction, percentages already resolved). See
/// [`LayoutTree::resolved_edges`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ResolvedEdges {
    /// Margins; an `auto` margin reads zero.
    pub margin: EdgeSizes,
    /// Border widths.
    pub border: EdgeSizes,
    /// Padding.
    pub padding: EdgeSizes,
}

/// Measures a leaf's content box. `known` sizes are imposed (Yoga's
/// "exactly"); `available` is the room there is ("at most" when definite).
/// Sizes are content-box: padding and border are already taken out.
///
/// The available height is not `MinContent`: in the block axis the
/// min-content size of a leaf is its content size, the same as its
/// max-content size (CSS Sizing 3 §5.1), so that question arrives as
/// `MaxContent` (unless the leaf's own style is a grid or a wrapping
/// column). The available width keeps the three modes.
pub type MeasureFn = Box<
    dyn FnMut(crate::Size<Option<f32>>, crate::Size<crate::AvailableSpace>) -> crate::Size<f32>,
>;

/// Returns a node's first baseline, from the top of its border box, for its
/// final width and height.
pub type BaselineFn = Box<dyn FnMut(f32, f32) -> f32>;

struct Node {
    /// In two halves, each shared with the nodes that have an equal one
    /// (see `stored_style`); the layout takes a handle of it per call
    /// instead of a copy of its 464 bytes.
    style: NodeStyle,
    /// Whether `style` has a percentage anywhere a percentage base matters
    /// (kept beside the style: the layout asks on every call, cache hits
    /// included, and reading it from the style means scanning it).
    percentages: bool,
    /// Whether the node's min-content height can differ from its
    /// max-content height (see [`block_min_content_differs`]).
    block_min_differs: bool,
    /// `display: contents`, kept beside the style like the two above: a
    /// container asks it of every child.
    contents: bool,
    /// Some child may be `display: contents`. Never false when one is; it
    /// may stay true after the last one left (the layout then only looks).
    contents_inside: bool,
    children: Vec<NodeId>,
    parent: Option<NodeId>,
    dirty: bool,
    /// Final layout, rounded to the pixel grid.
    layout: Layout,
    /// Layout before rounding: what the algorithm and the cache work with.
    unrounded: Layout,
    cache: crate::cache::Cache,
    measure: Option<MeasureFn>,
    /// Marks read off the layout's path, in one byte (see [`Marks`]): one
    /// field, so the node keeps the shape the layout was measured with.
    marks: Marks,
    baseline: Option<BaselineFn>,
    /// In-flow children on the first flex line (for the baseline).
    first_line: u32,
    /// Track definitions when the node is a grid container.
    grid: Option<Box<crate::GridTemplate>>,
    /// The parent grid's spanned track sizes and gap, handed down
    /// to a subgrid before its layout: (columns, rows).
    subgrid: Option<Box<SubgridTracks>>,
    /// This node's unrounded layout, or one below it, changed since the
    /// last rounding: rounding must visit this subtree.
    subtree_changed: bool,
    /// The parent's absolute position at the last rounding of this node.
    rounded_at: Option<(f32, f32)>,
    /// The last layout ([`LayoutTree::layout_run`]) that gave the node
    /// another size, or anything below it another box.
    changed_in: u32,
}

/// What a parent grid hands a subgrid: the spanned track sizes
/// and the gap, per axis.
#[derive(Debug, Default)]
pub(crate) struct SubgridTracks {
    pub(crate) columns: Option<(Vec<f32>, f32)>,
    pub(crate) rows: Option<(Vec<f32>, f32)>,
}

/// In the block axis the min-content size of a box is its content size, the
/// same as its max-content size (CSS Sizing 3 §5.1). The exceptions are the
/// containers whose block size depends on how much room they are given: a
/// wrapping column (it breaks into more columns) and a grid (its row sizing
/// reads the constraint).
fn block_min_content_differs(style: &StyleCore) -> bool {
    use crate::{Display, FlexDirection, FlexWrap};
    style.display == Display::Grid
        || (style.flex_wrap != FlexWrap::NoWrap
            && matches!(
                style.flex_direction,
                FlexDirection::Column | FlexDirection::ColumnReverse
            ))
}

/// Three marks of a node that the layout reads rarely or not at all.
#[derive(Debug, Clone, Copy, Default)]
struct Marks(u8);

impl Marks {
    /// The host said the width the node's measure gives does not depend on
    /// the height it is given (text); see
    /// [`LayoutTree::set_measure_ignores_height`].
    const MEASURE_IGNORES_HEIGHT: u8 = 1;
    /// The node is in the tree's list of changed layouts (see
    /// [`LayoutTree::track_layout_changes`]).
    const LAYOUT_CHANGED: u8 = 1 << 1;
    /// A padding or a margin of the style is a percentage: the node is laid
    /// out even when it is a leaf of a known size, so that the width the
    /// percentage is of is kept for [`LayoutTree::resolved_edges`].
    const PERCENT_EDGES: u8 = 1 << 2;

    fn has(self, mark: u8) -> bool {
        self.0 & mark != 0
    }

    fn set(&mut self, mark: u8, on: bool) {
        if on {
            self.0 |= mark;
        } else {
            self.0 &= !mark;
        }
    }
}

/// Whether a padding or a margin of the style is a percentage.
fn percent_edges(style: &NodeStyle) -> bool {
    let percent = |edges: &crate::Edges<crate::Length>| {
        edges
            .slots()
            .iter()
            .any(|length| matches!(length, crate::Length::Percent(_)))
    };
    percent(&style.rare.padding) || percent(&style.rare.margin)
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node")
            .field("style", &self.style)
            .field("children", &self.children)
            .field("parent", &self.parent)
            .field("dirty", &self.dirty)
            .field("layout", &self.layout)
            .field("measure", &self.measure.is_some())
            .field("baseline", &self.baseline.is_some())
            .finish()
    }
}

#[derive(Debug)]
struct Slot {
    generation: u32,
    node: Option<Node>,
}

/// Slots in one chunk of [`Slots`].
const CHUNK: usize = 1 << CHUNK_BITS;
const CHUNK_BITS: u32 = 8;

/// The slots of a tree, in chunks. One growing list copied every slot each
/// time it doubled (half the cost of building a large tree); here a
/// slot never moves once its chunk is full. The first chunk grows like a
/// plain list, so a small tree pays for the slots it has.
#[derive(Debug, Default)]
struct Slots {
    chunks: Vec<Vec<Slot>>,
    len: usize,
}

impl Slots {
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn get(&self, index: usize) -> Option<&Slot> {
        self.chunks
            .get(index >> CHUNK_BITS)?
            .get(index & (CHUNK - 1))
    }

    #[inline]
    fn get_mut(&mut self, index: usize) -> Option<&mut Slot> {
        self.chunks
            .get_mut(index >> CHUNK_BITS)?
            .get_mut(index & (CHUNK - 1))
    }

    fn push(&mut self, slot: Slot) {
        match self.chunks.last_mut() {
            Some(chunk) if chunk.len() < CHUNK => chunk.push(slot),
            last => {
                // The first chunk starts small; the others are whole.
                let mut chunk = Vec::with_capacity(if last.is_some() { CHUNK } else { 4 });
                chunk.push(slot);
                self.chunks.push(chunk);
            }
        }
        self.len += 1;
    }
}

/// The tree of layout nodes.
#[derive(Debug)]
pub struct LayoutTree {
    slots: Slots,
    free: Vec<u32>,
    live: usize,
    point_scale_factor: f32,
    stats: crate::cache::LayoutStats,
    /// Every node marked dirty since the last layout (cleaned after it,
    /// without visiting the clean ones).
    dirty_list: Vec<NodeId>,
    /// The scale of the last rounding (a new one rounds everything again).
    rounded_scale: Option<f32>,
    /// The direction an `Inherit` root takes (LTR unless set).
    root_direction: crate::Direction,
    /// Scratch vectors of the layout, reused across containers and passes.
    buffers: crate::flex::Buffers,
    /// Tests only: no question is answered from the cache.
    cache_off: bool,
    /// Styles recently given to nodes: a node whose style, or half of it,
    /// equals one of them shares it instead of holding a copy.
    styles: StylePools,
    /// The nodes whose box changed since the host last took the list;
    /// `None` while nobody asked for it (see
    /// [`Self::track_layout_changes`]).
    changed: Option<Vec<NodeId>>,
    /// See [`Self::layout_run`].
    run: u32,
}

impl Default for LayoutTree {
    fn default() -> Self {
        Self {
            slots: Slots::default(),
            free: Vec::new(),
            live: 0,
            point_scale_factor: 1.0,
            stats: crate::cache::LayoutStats::default(),
            dirty_list: Vec::new(),
            rounded_scale: None,
            root_direction: crate::Direction::Ltr,
            buffers: crate::flex::Buffers::default(),
            cache_off: false,
            styles: StylePools::default(),
            changed: None,
            run: 0,
        }
    }
}

impl LayoutTree {
    /// An empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// Physical pixels per point used to round layouts to the pixel grid
    /// (1 by default; 0 turns rounding off).
    pub fn set_point_scale_factor(&mut self, scale: f32) {
        self.point_scale_factor = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            0.0
        };
    }

    /// The direction a root whose style says `Direction::Inherit` lays out
    /// in (the host's text direction; LTR by default). A change marks every
    /// node dirty: positions along rows depend on it everywhere.
    pub fn set_root_direction(&mut self, direction: crate::Direction) {
        let direction = match direction {
            crate::Direction::Rtl => crate::Direction::Rtl,
            _ => crate::Direction::Ltr,
        };
        if direction == self.root_direction {
            return;
        }
        self.root_direction = direction;
        for index in 0..self.slots.len() {
            let Some(slot) = self.slots.get_mut(index) else {
                continue;
            };
            let generation = slot.generation;
            if let Some(node) = slot.node.as_mut() {
                node.cache.clear();
                node.subtree_changed = true;
                if !node.dirty {
                    node.dirty = true;
                    self.dirty_list.push(NodeId {
                        index: index as u32,
                        generation,
                    });
                }
            }
        }
    }

    /// The direction of an `Inherit` root (see [`Self::set_root_direction`]).
    pub fn root_direction(&self) -> crate::Direction {
        self.root_direction
    }

    /// The pixel-grid scale (see [`Self::set_point_scale_factor`]).
    pub fn point_scale_factor(&self) -> f32 {
        self.point_scale_factor
    }

    /// Lays out the tree under `root` in the available space, then rounds
    /// the boxes to the pixel grid. The root's own direction (`Inherit` is
    /// LTR) applies to the whole tree.
    pub fn compute_layout(
        &mut self,
        root: NodeId,
        available: crate::Size<crate::AvailableSpace>,
    ) -> Result<(), LayoutError> {
        let result = crate::flex::compute_root(self, root, available);
        if result.is_err() {
            // The pass stopped half-way: the dirty nodes it reached have
            // answers in their caches and are still dirty. Empty them, so
            // that dirty keeps meaning an empty cache (see `mark_dirty`).
            let list = std::mem::take(&mut self.dirty_list);
            for id in &list {
                if let Ok(node) = self.node_mut(*id) {
                    node.cache.clear();
                }
            }
            self.dirty_list = list;
        }
        result
    }

    /// Gives a leaf a content measure (text, an image, a custom widget). A
    /// node with a measure lays out no children. Marks the node dirty.
    pub fn set_measure(
        &mut self,
        id: NodeId,
        measure: Option<MeasureFn>,
    ) -> Result<(), LayoutError> {
        let node = self.node_mut(id)?;
        node.measure = measure;
        node.marks.set(Marks::MEASURE_IGNORES_HEIGHT, false);
        self.mark_dirty(id)
    }

    /// Says whether the width the node's measure gives is the same whatever
    /// height it is handed: true of text, false of anything that keeps a
    /// proportion (an image). `false` until said otherwise, and again after
    /// every [`Self::set_measure`].
    ///
    /// It lets the layout answer "how wide at this height?" with the answer
    /// to "how wide?", for the leaf and for the containers above it: in a
    /// tree of nested rows and columns that is a third of the work of a
    /// first layout. Marks the node dirty when it changes.
    pub fn set_measure_ignores_height(
        &mut self,
        id: NodeId,
        ignores: bool,
    ) -> Result<(), LayoutError> {
        let node = self.node_mut(id)?;
        if node.marks.has(Marks::MEASURE_IGNORES_HEIGHT) == ignores {
            return Ok(());
        }
        node.marks.set(Marks::MEASURE_IGNORES_HEIGHT, ignores);
        self.mark_dirty(id)
    }

    /// Whether the width of `id` is the same whatever height is imposed on
    /// it, so that a question with an imposed height and no imposed width
    /// can take its width from the same question without the height.
    ///
    /// True when nothing in the subtree turns a height into a width: no
    /// `aspect-ratio`, no size keyword, no grid, no wrapping, and no measure
    /// but the ones the host vouched for. Erring towards `false` only costs
    /// time. Worked out once per node and kept with its cache, which is
    /// emptied by every change below the node.
    pub(crate) fn width_ignores_height(&mut self, id: NodeId) -> Result<bool, LayoutError> {
        use crate::{Display, FlexWrap, PositionType};
        let node = self.node(id)?;
        if let Some(known) = node.cache.width_ignores_height() {
            return Ok(known);
        }
        let style = &node.style;
        let plain = style.aspect_ratio.is_none()
            && style.size_keywords == crate::SizeKeywords::default()
            && style.display == Display::Flex;
        let mut ignores = if !plain {
            false
        } else if node.measure.is_some() {
            node.marks.has(Marks::MEASURE_IGNORES_HEIGHT)
        } else {
            style.flex_wrap == FlexWrap::NoWrap
        };
        // The children that take part: not the hidden ones nor the absolute
        // ones, which give the container no size.
        let mut at = 0;
        while ignores && self.node(id)?.measure.is_none() {
            let Some(&child) = self.node(id)?.children.get(at) else {
                break;
            };
            at += 1;
            let style = &self.node(child)?.style;
            let apart =
                style.display == Display::None || style.position_type == PositionType::Absolute;
            ignores = apart || self.width_ignores_height(child)?;
        }
        self.node_mut(id)?.cache.set_width_ignores_height(ignores);
        Ok(ignores)
    }

    /// Whether the cache is off (tests): then no answer is taken from
    /// another question either.
    pub(crate) fn cache_is_off(&self) -> bool {
        self.cache_off
    }

    /// Whether the node has a content measure.
    pub fn has_measure(&self, id: NodeId) -> Result<bool, LayoutError> {
        Ok(self.node(id)?.measure.is_some())
    }

    /// Gives a node its own first baseline (text). Without it, a node's
    /// baseline comes from its children, or is its bottom edge.
    pub fn set_baseline(
        &mut self,
        id: NodeId,
        baseline: Option<BaselineFn>,
    ) -> Result<(), LayoutError> {
        self.node_mut(id)?.baseline = baseline;
        self.mark_dirty(id)
    }

    pub(crate) fn call_measure(
        &mut self,
        id: NodeId,
        known: crate::Size<Option<f32>>,
        available: crate::Size<crate::AvailableSpace>,
    ) -> Result<Option<crate::Size<f32>>, LayoutError> {
        let node = self.node_mut(id)?;
        let size = node.measure.as_mut().map(|m| m(known, available));
        if size.is_some() {
            self.stats.measure_calls += 1;
        }
        Ok(size)
    }

    pub(crate) fn call_baseline(
        &mut self,
        id: NodeId,
        width: f32,
        height: f32,
    ) -> Result<Option<f32>, LayoutError> {
        Ok(self
            .node_mut(id)?
            .baseline
            .as_mut()
            .map(|b| b(width, height)))
    }

    /// Sets a grid container's tracks (used with `Display::Grid`). Marks the
    /// node dirty.
    pub fn set_grid_template(
        &mut self,
        id: NodeId,
        template: Option<crate::GridTemplate>,
    ) -> Result<(), LayoutError> {
        self.node_mut(id)?.grid = template.map(Box::new);
        self.mark_dirty(id)
    }

    /// A grid container's tracks, when set.
    pub fn grid_template(&self, id: NodeId) -> Result<Option<&crate::GridTemplate>, LayoutError> {
        Ok(self.node(id)?.grid.as_deref())
    }

    pub(crate) fn set_first_line(&mut self, id: NodeId, count: usize) -> Result<(), LayoutError> {
        self.node_mut(id)?.first_line = u32::try_from(count).unwrap_or(u32::MAX);
        Ok(())
    }

    /// The parent grid hands a subgrid the tracks it spans on one
    /// axis (sizes and gap); `None` clears the axis. No dirty mark: it is
    /// set on every layout of the parent.
    pub(crate) fn set_subgrid_tracks(
        &mut self,
        id: NodeId,
        rows: bool,
        tracks: Option<(Vec<f32>, f32)>,
    ) -> Result<(), LayoutError> {
        let node = self.node_mut(id)?;
        let slot = node.subgrid.get_or_insert_with(Default::default);
        let current = if rows {
            &mut slot.rows
        } else {
            &mut slot.columns
        };
        if *current != tracks {
            *current = tracks;
            // The cached layout was made with other tracks.
            node.cache.clear();
        }
        Ok(())
    }

    /// The tracks handed down for one axis, if any.
    pub(crate) fn subgrid_tracks(
        &self,
        id: NodeId,
        rows: bool,
    ) -> Result<Option<&(Vec<f32>, f32)>, LayoutError> {
        Ok(self.node(id)?.subgrid.as_deref().and_then(|s| {
            if rows {
                s.rows.as_ref()
            } else {
                s.columns.as_ref()
            }
        }))
    }

    pub(crate) fn first_line(&self, id: NodeId) -> Result<usize, LayoutError> {
        Ok(match self.node(id)?.first_line {
            u32::MAX => usize::MAX,
            count => count as usize,
        })
    }

    /// Work counters since the last [`Self::reset_stats`].
    pub fn stats(&self) -> crate::cache::LayoutStats {
        self.stats
    }

    /// Zeroes the work counters.
    pub fn reset_stats(&mut self) {
        self.stats = crate::cache::LayoutStats::default();
    }

    pub(crate) fn stats_mut(&mut self) -> &mut crate::cache::LayoutStats {
        &mut self.stats
    }

    pub(crate) fn cache_get(
        &self,
        id: NodeId,
        key: &crate::cache::CacheKey,
        perform: bool,
    ) -> Result<Option<crate::Size<f32>>, LayoutError> {
        if self.cache_off {
            return Ok(None);
        }
        let node = self.node(id)?;
        Ok(node.cache.get(key, perform, node.children.is_empty()))
    }

    pub(crate) fn cache_store(
        &mut self,
        id: NodeId,
        key: crate::cache::CacheKey,
        size: crate::Size<f32>,
        perform: bool,
    ) -> Result<(), LayoutError> {
        self.node_mut(id)?.cache.store(key, size, perform);
        Ok(())
    }

    pub(crate) fn unrounded(&self, id: NodeId) -> Result<Layout, LayoutError> {
        Ok(self.node(id)?.unrounded)
    }

    #[inline]
    pub(crate) fn set_rounded(&mut self, id: NodeId, layout: Layout) -> Result<(), LayoutError> {
        // Nobody asked for the list of changes: the box is written and
        // that is all (the rounding pass comes here for every node it
        // visits).
        if self.changed.is_none() {
            self.node_mut(id)?.layout = layout;
            return Ok(());
        }
        self.set_rounded_listed(id, layout)
    }

    /// [`Self::set_rounded`] while the list of changed boxes is kept.
    #[inline(never)]
    fn set_rounded_listed(&mut self, id: NodeId, layout: Layout) -> Result<(), LayoutError> {
        let node = self.node_mut(id)?;
        if node.layout == layout {
            return Ok(());
        }
        node.layout = layout;
        if !node.marks.has(Marks::LAYOUT_CHANGED) {
            node.marks.set(Marks::LAYOUT_CHANGED, true);
            if let Some(changed) = self.changed.as_mut() {
                changed.push(id);
            }
        }
        Ok(())
    }

    pub(crate) fn set_layout(&mut self, id: NodeId, layout: Layout) -> Result<(), LayoutError> {
        let node = self.node_mut(id)?;
        if node.unrounded == layout {
            return Ok(());
        }
        node.unrounded = layout;
        self.mark_unrounded(id)
    }

    /// Rounding must visit this node, so every ancestor up to it. The walk
    /// stops at a marked ancestor, whose own are marked too: true of a new
    /// node, marked from the start, because the parent it joins is marked
    /// when it does.
    fn mark_unrounded(&mut self, id: NodeId) -> Result<(), LayoutError> {
        let mut current = Some(id);
        while let Some(node_id) = current {
            let node = self.node_mut(node_id)?;
            if node.subtree_changed && node_id != id {
                break;
            }
            node.subtree_changed = true;
            current = node.parent;
        }
        Ok(())
    }

    /// Whether rounding can skip this subtree: nothing in it changed and the
    /// parent sits where it was at the last rounding.
    pub(crate) fn rounding_current(
        &self,
        id: NodeId,
        parent_at: (f32, f32),
        scale: f32,
    ) -> Result<bool, LayoutError> {
        let node = self.node(id)?;
        Ok(self.rounded_scale == Some(scale)
            && !node.subtree_changed
            && node.rounded_at == Some(parent_at))
    }

    /// `changed`: the node has another size, or something below it another
    /// box.
    pub(crate) fn rounding_done(
        &mut self,
        id: NodeId,
        parent_at: (f32, f32),
        changed: bool,
    ) -> Result<(), LayoutError> {
        let run = self.run;
        let node = self.node_mut(id)?;
        node.subtree_changed = false;
        node.rounded_at = Some(parent_at);
        if changed {
            node.changed_in = run;
        }
        Ok(())
    }

    pub(crate) fn begin_run(&mut self) {
        self.run += 1;
    }

    /// How many layouts this tree has done. Read after one, to ask
    /// [`Self::changed_inside_since`] about those that come later.
    pub fn layout_run(&self) -> u32 {
        self.run
    }

    /// Whether a layout after `run` ([`Self::layout_run`]) gave the node
    /// another size, or any node below it another box. False for a node that
    /// only changed place with all it holds. Costs one look, not a walk.
    pub fn changed_inside_since(&self, id: NodeId, run: u32) -> Result<bool, LayoutError> {
        Ok(self.node(id)?.changed_in > run)
    }

    pub(crate) fn set_rounded_scale(&mut self, scale: f32) {
        self.rounded_scale = Some(scale);
    }

    /// Number of live nodes.
    pub fn len(&self) -> usize {
        self.live
    }

    /// `true` when the tree has no node.
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Creates a node with no parent and no children. New nodes are dirty.
    pub fn new_node(&mut self, style: Style) -> NodeId {
        let (core, rare) = style.split();
        let style = self.styles.share(core, rare);
        let mut marks = Marks::default();
        marks.set(Marks::PERCENT_EDGES, percent_edges(&style));
        let node = Node {
            percentages: crate::flex::uses_percentages(&style),
            block_min_differs: block_min_content_differs(&style),
            contents: style.display == crate::Display::Contents,
            contents_inside: false,
            style,
            children: Vec::new(),
            parent: None,
            dirty: true,
            layout: Layout::default(),
            unrounded: Layout::default(),
            cache: crate::cache::Cache::default(),
            measure: None,
            marks,
            baseline: None,
            first_line: u32::MAX,
            grid: None,
            subgrid: None,
            subtree_changed: true,
            rounded_at: None,
            changed_in: 0,
        };
        self.live += 1;
        if let Some(index) = self.free.pop() {
            if let Some(slot) = self.slots.get_mut(index as usize) {
                slot.generation = slot.generation.wrapping_add(1);
                slot.node = Some(node);
                let id = NodeId {
                    index,
                    generation: slot.generation,
                };
                self.dirty_list.push(id);
                return id;
            }
        }
        let index = self.slots.len() as u32;
        self.slots.push(Slot {
            generation: 0,
            node: Some(node),
        });
        let id = NodeId {
            index,
            generation: 0,
        };
        self.dirty_list.push(id);
        id
    }

    fn node(&self, id: NodeId) -> Result<&Node, LayoutError> {
        self.slots
            .get(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.node.as_ref())
            .ok_or(LayoutError::InvalidNode)
    }

    fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, LayoutError> {
        self.slots
            .get_mut(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.node.as_mut())
            .ok_or(LayoutError::InvalidNode)
    }

    /// Removes a node. It leaves its parent; its children become roots.
    pub fn remove(&mut self, id: NodeId) -> Result<(), LayoutError> {
        let node = self.node(id)?;
        let parent = node.parent;
        let children = node.children.clone();
        if let Some(parent) = parent {
            if let Ok(p) = self.node_mut(parent) {
                p.children.retain(|c| *c != id);
            }
            self.mark_dirty(parent)?;
        }
        for child in children {
            if let Ok(c) = self.node_mut(child) {
                c.parent = None;
                if !c.dirty {
                    c.dirty = true;
                    // Dirty means an empty cache (see `mark_dirty`).
                    c.cache.clear();
                    self.dirty_list.push(child);
                }
            }
        }
        if let Some(slot) = self.slots.get_mut(id.index as usize) {
            slot.node = None;
        }
        self.free.push(id.index);
        self.live -= 1;
        Ok(())
    }

    /// The style of a node: a copy, put together from the two halves the
    /// tree keeps.
    pub fn style(&self, id: NodeId) -> Result<Style, LayoutError> {
        Ok(self.node(id)?.style.whole())
    }

    /// The style of a node as the tree keeps it, shared: for the layout,
    /// which holds it while it changes the tree.
    pub(crate) fn shared_style(&self, id: NodeId) -> Result<NodeStyle, LayoutError> {
        Ok(self.node(id)?.style.clone())
    }

    /// The style of a node as the tree keeps it, borrowed.
    pub(crate) fn stored_style(&self, id: NodeId) -> Result<&NodeStyle, LayoutError> {
        Ok(&self.node(id)?.style)
    }

    /// Whether the node's style is `style`. Cheaper than comparing with
    /// [`Self::style`], which puts a copy together first: a host that keeps
    /// the style it wants per node asks this on every pass.
    pub fn style_is(&self, id: NodeId, style: &Style) -> Result<bool, LayoutError> {
        Ok(self.node(id)?.style.equals(style))
    }

    /// Replaces the style. An equal style changes nothing; a different one
    /// marks the node and its ancestors dirty.
    pub fn set_style(&mut self, id: NodeId, style: Style) -> Result<(), LayoutError> {
        let old = &self.node(id)?.style;
        if old.equals(&style) {
            return Ok(());
        }
        let old = old.clone();
        let (core, rare) = style.split();
        let style = self.styles.share_changed(&old, core, rare);
        let node = self.node_mut(id)?;
        node.percentages = crate::flex::uses_percentages(&style);
        node.block_min_differs = block_min_content_differs(&style);
        node.contents = style.display == crate::Display::Contents;
        node.marks.set(Marks::PERCENT_EDGES, percent_edges(&style));
        node.style = style;
        if node.contents {
            if let Some(parent) = node.parent {
                self.node_mut(parent)?.contents_inside = true;
            }
        }
        self.mark_dirty(id)
    }

    /// A measure pass laid out part of `id`'s subtree at a size that may
    /// not be the final one (a baseline can only be read from a subtree
    /// that is in place). What `id` and its ancestors cached as their last
    /// layout no longer describes the tree: their next layout pass must
    /// run, not be answered from the cache.
    pub(crate) fn forget_layout(&mut self, id: NodeId) -> Result<(), LayoutError> {
        let mut current = Some(id);
        while let Some(node_id) = current {
            let node = self.node_mut(node_id)?;
            node.cache.forget_layout();
            current = node.parent;
        }
        Ok(())
    }

    /// [`Self::forget_layout`] for `id` alone.
    pub(crate) fn forget_own_layout(&mut self, id: NodeId) -> Result<(), LayoutError> {
        self.node_mut(id)?.cache.forget_layout();
        Ok(())
    }

    /// Turns the cache off: every question is computed. For tests that
    /// need the answer of the algorithm alone, to compare the cached one
    /// with. Slow on deep trees (each pass repeats the passes below it).
    #[doc(hidden)]
    pub fn set_cache_off(&mut self, off: bool) {
        self.cache_off = off;
    }

    /// The children that take part in the layout of `id`: its own, with
    /// every `display: contents` child replaced by that child's children
    /// (and so on down), in order.
    pub(crate) fn flow_children(
        &self,
        id: NodeId,
        out: &mut Vec<NodeId>,
    ) -> Result<(), LayoutError> {
        let node = self.node(id)?;
        if !node.contents_inside {
            out.extend_from_slice(&node.children);
            return Ok(());
        }
        for &child in &node.children {
            if self.node(child)?.contents {
                self.flow_children(child, out)?;
            } else {
                out.push(child);
            }
        }
        Ok(())
    }

    /// Gives every `display: contents` child of `id` (and the ones nested in
    /// them) its empty box at the origin of `id`.
    pub(crate) fn place_contents(&mut self, id: NodeId) -> Result<(), LayoutError> {
        if !self.node(id)?.contents_inside {
            return Ok(());
        }
        let mut at = 0;
        while let Some(&child) = self.node(id)?.children.get(at) {
            at += 1;
            if self.node(child)?.contents {
                self.set_layout(child, Layout::default())?;
                self.place_contents(child)?;
            }
        }
        Ok(())
    }

    pub(crate) fn buffers(&mut self) -> &mut crate::flex::Buffers {
        &mut self.buffers
    }

    /// What the layout needs of the style to build a cache key: whether it
    /// uses a percentage and whether its min-content height can differ from
    /// its max-content height (see `Node::percentages`).
    pub(crate) fn key_flags(&self, id: NodeId) -> Result<(bool, bool), LayoutError> {
        let node = self.node(id)?;
        Ok((node.percentages, node.block_min_differs))
    }

    /// Whether the node has no children and no percentage in its padding
    /// or margins: with no grid and no size keyword either, a node its
    /// container need not lay out once it knows its size.
    pub(crate) fn bare_leaf(&self, id: NodeId) -> Result<bool, LayoutError> {
        let node = self.node(id)?;
        Ok(node.children.is_empty() && !node.marks.has(Marks::PERCENT_EDGES))
    }

    /// The direction a node inherits: that of the nearest ancestor that
    /// has one, else the tree's root direction.
    fn inherited_direction(&self, id: NodeId) -> Result<crate::Direction, LayoutError> {
        let mut current = self.node(id)?.parent;
        while let Some(above) = current {
            let node = self.node(above)?;
            if node.style.direction != crate::Direction::Inherit {
                return Ok(node.style.direction);
            }
            current = node.parent;
        }
        Ok(self.root_direction)
    }

    /// The children of a node, in order.
    pub fn children(&self, id: NodeId) -> Result<&[NodeId], LayoutError> {
        Ok(&self.node(id)?.children)
    }

    /// The parent of a node (`None` for a root).
    pub fn parent(&self, id: NodeId) -> Result<Option<NodeId>, LayoutError> {
        Ok(self.node(id)?.parent)
    }

    fn is_ancestor_or_self(&self, ancestor: NodeId, mut node: NodeId) -> bool {
        loop {
            if node == ancestor {
                return true;
            }
            match self.node(node).ok().and_then(|n| n.parent) {
                Some(parent) => node = parent,
                None => return false,
            }
        }
    }

    /// Replaces the children of a node. A child that had another parent
    /// leaves it. Equal children change nothing.
    pub fn set_children(&mut self, id: NodeId, children: &[NodeId]) -> Result<(), LayoutError> {
        if self.node(id)?.children == children {
            return Ok(());
        }
        for child in children {
            if self.above(*child, id)? {
                return Err(LayoutError::Cycle);
            }
        }
        let mut list = std::mem::take(&mut self.node_mut(id)?.children);
        for child in &list {
            if let Ok(c) = self.node_mut(*child) {
                if c.parent == Some(id) {
                    c.parent = None;
                }
            }
        }
        let mut contents_inside = false;
        for child in children {
            let node = self.node_mut(*child)?;
            contents_inside |= node.contents;
            let previous = node.parent.replace(id);
            if let Some(previous) = previous.filter(|p| *p != id) {
                if let Ok(p) = self.node_mut(previous) {
                    p.children.retain(|c| c != child);
                }
                self.mark_dirty(previous)?;
            }
        }
        // The list keeps its allocation.
        list.clear();
        list.extend_from_slice(children);
        let node = self.node_mut(id)?;
        node.contents_inside = contents_inside;
        node.children = list;
        self.mark_unrounded(id)?;
        self.mark_dirty(id)
    }

    /// Whether `child` may not go under `id`: it is `id` or above it.
    fn above(&self, child: NodeId, id: NodeId) -> Result<bool, LayoutError> {
        let node = self.node(child)?;
        // Only a node with children of its own, and not already under
        // `id`, can be above `id`: the others need no walk up the tree
        // (a list that grows by one child asked it of every child).
        Ok(child == id
            || (node.parent != Some(id)
                && !node.children.is_empty()
                && self.is_ancestor_or_self(child, id)))
    }

    /// Puts `child` among the children of `id`, before the child now at
    /// `index` (at the end when `index` is the number of children or
    /// more). A child that had another parent leaves it; one that was
    /// already under `id` moves to the new place. Costs the children after
    /// the place, not the whole list as [`Self::set_children`] does.
    pub fn insert_child(
        &mut self,
        id: NodeId,
        index: usize,
        child: NodeId,
    ) -> Result<(), LayoutError> {
        self.node(id)?;
        if self.above(child, id)? {
            return Err(LayoutError::Cycle);
        }
        let node = self.node_mut(child)?;
        let contents = node.contents;
        if let Some(previous) = node.parent.replace(id) {
            if let Ok(p) = self.node_mut(previous) {
                p.children.retain(|c| *c != child);
            }
            if previous != id {
                self.mark_dirty(previous)?;
            }
        }
        let node = self.node_mut(id)?;
        let at = index.min(node.children.len());
        node.children.insert(at, child);
        node.contents_inside |= contents;
        self.mark_unrounded(id)?;
        self.mark_dirty(id)
    }

    /// Takes `child` out of the children of `id`; it becomes a root.
    /// `Ok(false)`, and nothing changes, when it is not a child of `id`.
    pub fn remove_child(&mut self, id: NodeId, child: NodeId) -> Result<bool, LayoutError> {
        self.node(id)?;
        let node = self.node_mut(child)?;
        if node.parent != Some(id) {
            return Ok(false);
        }
        node.parent = None;
        self.node_mut(id)?.children.retain(|c| *c != child);
        self.mark_dirty(id)?;
        Ok(true)
    }

    /// Marks a node and every ancestor dirty and clears their caches (the next
    /// layout recomputes them; siblings keep their results). Style and child
    /// changes do this already; call it when what a measure function measures
    /// changed (new text, a loaded image).
    ///
    /// Stops at the first node that is already dirty: its cache
    /// is empty and its ancestors are dirty since it was marked.
    pub fn mark_dirty(&mut self, id: NodeId) -> Result<(), LayoutError> {
        let mut current = Some(id);
        while let Some(node_id) = current {
            let node = self.node_mut(node_id)?;
            if node.dirty {
                // A dirty node has an empty cache and dirty ancestors already
                // (it got both when it was marked, and nothing fills a cache
                // or cleans a node but a layout, which cleans them all).
                break;
            }
            node.dirty = true;
            node.cache.clear();
            current = node.parent;
            self.dirty_list.push(node_id);
        }
        Ok(())
    }

    /// How many nodes need layout: the dirty ones. Costs the number of nodes
    /// marked since the last layout, not the size of the tree.
    pub fn dirty_count(&self) -> usize {
        self.dirty_list
            .iter()
            .filter(|id| self.node(**id).is_ok_and(|node| node.dirty))
            .count()
    }

    /// Whether a node needs layout.
    pub fn is_dirty(&self, id: NodeId) -> Result<bool, LayoutError> {
        Ok(self.node(id)?.dirty)
    }

    /// Clears every dirty mark (after a full layout). Visits only the nodes
    /// that were dirty.
    pub fn mark_all_clean(&mut self) {
        let list = std::mem::take(&mut self.dirty_list);
        for id in &list {
            if let Ok(node) = self.node_mut(*id) {
                node.dirty = false;
            }
        }
        // Keep the allocation for the next layout.
        self.dirty_list = list;
        self.dirty_list.clear();
    }

    /// The computed box of a node (zero before the first layout).
    pub fn layout(&self, id: NodeId) -> Result<Layout, LayoutError> {
        Ok(self.node(id)?.layout)
    }

    /// Starts or stops keeping the list of nodes whose box changed
    /// ([`Self::layout_changes`]). Off by default: a tree nobody asks pays
    /// nothing. Turning it off, or on again, empties the list.
    pub fn track_layout_changes(&mut self, on: bool) {
        self.clear_layout_changes();
        self.changed = on.then(Vec::new);
    }

    /// The nodes whose box (position in the parent, or size) is not the one
    /// they had when the list was last cleared, in the order the layouts
    /// reached them; a new node is in it after its first layout unless its
    /// box is all zeros. A node that only moved with its parent is not: its
    /// box is relative to the parent. Ids of nodes removed since may remain.
    ///
    /// A host reads it after [`Self::compute_layout`] to update only what
    /// changed, instead of comparing the box of every node, then calls
    /// [`Self::clear_layout_changes`]. Empty unless
    /// [`Self::track_layout_changes`] turned it on.
    pub fn layout_changes(&self) -> &[NodeId] {
        self.changed.as_deref().unwrap_or_default()
    }

    /// Whether the node is in [`Self::layout_changes`].
    pub fn has_new_layout(&self, id: NodeId) -> Result<bool, LayoutError> {
        Ok(self.node(id)?.marks.has(Marks::LAYOUT_CHANGED))
    }

    /// Empties [`Self::layout_changes`]. Costs the length of the list.
    pub fn clear_layout_changes(&mut self) {
        let Some(mut list) = self.changed.take() else {
            return;
        };
        for id in &list {
            if let Ok(node) = self.node_mut(*id) {
                node.marks.set(Marks::LAYOUT_CHANGED, false);
            }
        }
        // Keep the allocation for the next layout.
        list.clear();
        self.changed = Some(list);
    }

    /// The margin, border and padding the last layout gave the node, in
    /// points on physical sides. Worked out when asked, from the style, the
    /// direction of the ancestors and, for percentages, the width the last
    /// layout resolved them against (kept with the node's cache: no more is
    /// stored per node for this). Before the first layout of the node,
    /// percentages read zero.
    pub fn resolved_edges(&self, id: NodeId) -> Result<ResolvedEdges, LayoutError> {
        let node = self.node(id)?;
        let (inherited, base) = match node.cache.layout_base() {
            Some(base) => base,
            None => (self.inherited_direction(id)?, None),
        };
        let style = &node.style;
        let dir = match (style.direction, inherited) {
            (crate::Direction::Inherit, crate::Direction::Inherit) => crate::Direction::Ltr,
            (crate::Direction::Inherit, inherited) => inherited,
            (own, _) => own,
        };
        // The rules of the layout (`flex::resolve_margins` and its
        // neighbours), written again here: those are on the path of every
        // node, and one more caller changes how they are compiled into it
        // (measured: 3% to 8% on a first layout).
        let base = base.unwrap_or(f32::NAN);
        let length = |edges: &crate::Edges<crate::Length>, side| {
            edges.resolve(side, dir).resolve(base).unwrap_or(0.0)
        };
        let rare = &style.rare;
        Ok(ResolvedEdges {
            margin: EdgeSizes::from_sides(|side| length(&rare.margin, side)),
            border: EdgeSizes::from_sides(|side| {
                rare.border.resolve(side, dir).unwrap_or(0.0).max(0.0)
            }),
            padding: EdgeSizes::from_sides(|side| length(&rare.padding, side).max(0.0)),
        })
    }

    /// The content box of a node: its box ([`Self::layout`], relative to
    /// the parent) without border and padding. Never negative in size.
    pub fn content_box(&self, id: NodeId) -> Result<Layout, LayoutError> {
        let layout = self.node(id)?.layout;
        let edges = self.resolved_edges(id)?;
        let (left, top) = (
            edges.border.left + edges.padding.left,
            edges.border.top + edges.padding.top,
        );
        let (across, down) = (
            edges.border.horizontal() + edges.padding.horizontal(),
            edges.border.vertical() + edges.padding.vertical(),
        );
        Ok(Layout {
            x: layout.x + left,
            y: layout.y + top,
            width: (layout.width - across).max(0.0),
            height: (layout.height - down).max(0.0),
        })
    }

    /// The rectangle that holds the boxes of every child of the node, from
    /// the node's own top-left corner: `(left, top, right, bottom)`, where
    /// `left` and `top` are zero or negative and `right` and `bottom` zero
    /// or more. What a scroll container scrolls over. The children of a
    /// `display: contents` child count as the node's; hidden children are
    /// skipped. Costs the number of children; nothing is stored.
    pub fn children_extent(&self, id: NodeId) -> Result<(f32, f32, f32, f32), LayoutError> {
        let mut extent = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        self.extend_extent(id, &mut extent)?;
        Ok(extent)
    }

    fn extend_extent(
        &self,
        id: NodeId,
        extent: &mut (f32, f32, f32, f32),
    ) -> Result<(), LayoutError> {
        for &child in &self.node(id)?.children {
            let node = self.node(child)?;
            if node.contents {
                self.extend_extent(child, extent)?;
                continue;
            }
            if node.style.display == crate::Display::None {
                continue;
            }
            let b = node.layout;
            extent.0 = extent.0.min(b.x);
            extent.1 = extent.1.min(b.y);
            extent.2 = extent.2.max(b.x + b.width);
            extent.3 = extent.3.max(b.y + b.height);
        }
        Ok(())
    }

    /// Whether some child reaches outside the node's box (by more than a
    /// hundredth of a point): the content did not fit.
    pub fn has_overflow(&self, id: NodeId) -> Result<bool, LayoutError> {
        const SLACK: f32 = 0.01;
        let (left, top, right, bottom) = self.children_extent(id)?;
        let layout = self.node(id)?.layout;
        Ok(left < -SLACK
            || top < -SLACK
            || right > layout.width + SLACK
            || bottom > layout.height + SLACK)
    }
}

#[cfg(test)]
mod size_tests {
    /// A node is what a layout walks: its size is watched (the style is
    /// shared, the cache entries are packed, the parent sizes of the cache
    /// keys are kept apart for the nodes that have them, and the style is two
    /// shared halves, so two pointers).
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "sizes are asserted for 64-bit pointers"
    )]
    fn a_node_stays_small() {
        assert!(
            std::mem::size_of::<super::Node>() <= 424,
            "{} bytes",
            std::mem::size_of::<super::Node>()
        );
        assert_eq!(std::mem::size_of::<crate::cache::Cache>(), 264);
    }
}

#[cfg(test)]
mod storage_tests {
    /// The style of a node is compared without a copy of it; every
    /// field counts, in either half.
    #[test]
    fn a_style_is_told_from_one_that_differs_in_any_half() -> Result<(), super::LayoutError> {
        use crate::{Edge, Length, Style};
        let mut tree = super::LayoutTree::new();
        let mut style = Style::default();
        style.padding.set(Edge::Top, Length::Points(3.0));
        style.flex_grow = 2.0;
        let id = tree.new_node(style);
        assert!(tree.style_is(id, &style)?);
        let mut other = style;
        other.flex_grow = 1.0;
        assert!(!tree.style_is(id, &other)?);
        let mut other = style;
        other.inset.set(Edge::Left, Length::Points(1.0));
        assert!(!tree.style_is(id, &other)?);
        tree.set_style(id, other)?;
        assert!(tree.style_is(id, &other)?);
        assert_eq!(tree.style(id)?, other);
        Ok(())
    }

    /// A child list that changes asks "is this child above the
    /// parent?" only of the children that could be. The answers stay the
    /// same: a cycle is refused and leaves the tree as it was, a child taken
    /// from another parent leaves it, a dropped child becomes a root.
    #[test]
    fn a_changed_child_list_keeps_parents_and_refuses_cycles() -> Result<(), super::LayoutError> {
        use super::LayoutError;
        let mut tree = super::LayoutTree::new();
        let node = |tree: &mut super::LayoutTree| tree.new_node(crate::Style::default());
        let (root, middle, list) = (node(&mut tree), node(&mut tree), node(&mut tree));
        let leaves: Vec<_> = (0..5).map(|_| node(&mut tree)).collect();
        tree.set_children(root, &[middle])?;
        tree.set_children(middle, &[list])?;
        for count in 1..=leaves.len() {
            tree.set_children(list, leaves.get(..count).unwrap_or_default())?;
        }
        assert_eq!(tree.children(list)?, leaves.as_slice());
        // Above the parent: itself, its parent, its grandparent.
        for above in [list, middle, root] {
            let mut with = leaves.clone();
            with.push(above);
            assert_eq!(tree.set_children(list, &with), Err(LayoutError::Cycle));
            assert_eq!(tree.children(list)?, leaves.as_slice());
        }
        // A subtree that is not above it is accepted, and leaves its parent.
        let other = node(&mut tree);
        let inner = node(&mut tree);
        tree.set_children(other, &[inner])?;
        tree.set_children(root, &[middle, other])?;
        tree.set_children(list, &[other])?;
        assert_eq!(tree.children(root)?, &[middle]);
        assert_eq!(tree.parent(other)?, Some(list));
        for leaf in &leaves {
            assert_eq!(tree.parent(*leaf)?, None);
        }
        Ok(())
    }

    use super::*;
    fn sized(width: f32) -> Style {
        Style {
            size: crate::Size::new(crate::Length::Points(width), crate::Length::Auto),
            ..Style::default()
        }
    }

    /// Nodes with equal styles hold the same two halves,
    /// whether the style came with the node or was set later; nodes that
    /// differ in size alone still share the edges half.
    #[test]
    fn equal_styles_are_shared() -> Result<(), LayoutError> {
        let mut tree = LayoutTree::new();
        let a = tree.new_node(sized(10.0));
        let b = tree.new_node(sized(10.0));
        let c = tree.new_node(sized(20.0));
        let shares = |tree: &LayoutTree, x, y| -> Result<(bool, bool), LayoutError> {
            Ok(tree.stored_style(x)?.shares_with(tree.stored_style(y)?))
        };
        assert_eq!(shares(&tree, a, b)?, (true, true));
        assert_eq!(shares(&tree, a, c)?, (false, true));
        tree.set_style(c, sized(10.0))?;
        assert_eq!(shares(&tree, a, c)?, (true, true));
        // Changing one node leaves the others with what they had.
        tree.set_style(a, sized(30.0))?;
        assert_eq!(tree.style(a)?.size.width, crate::Length::Points(30.0));
        assert_eq!(tree.style(b)?.size.width, crate::Length::Points(10.0));
        assert_eq!(tree.style(c)?.size.width, crate::Length::Points(10.0));
        // A change of padding alone keeps the common half.
        let mut padded = sized(10.0);
        padded
            .padding
            .set(crate::Edge::All, crate::Length::Points(4.0));
        tree.set_style(b, padded)?;
        assert_eq!(shares(&tree, b, c)?, (true, false));
        assert_eq!(tree.style(b)?, padded);
        Ok(())
    }

    /// The slots live in chunks. Every node stays reachable as the
    /// tree grows past many chunks, and a removed node's slot is used again.
    #[test]
    fn nodes_stay_reachable_across_chunks() -> Result<(), LayoutError> {
        let mut tree = LayoutTree::new();
        let count = CHUNK * 5 + 7;
        let ids: Vec<NodeId> = (0..count).map(|i| tree.new_node(sized(i as f32))).collect();
        assert_eq!(tree.len(), count);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(tree.style(*id)?.size.width, crate::Length::Points(i as f32));
        }
        let Some(&gone) = ids.get(CHUNK + 3) else {
            return Err(LayoutError::InvalidNode);
        };
        tree.remove(gone)?;
        assert_eq!(tree.style(gone), Err(LayoutError::InvalidNode));
        let again = tree.new_node(sized(1.0));
        assert_eq!(again.index, gone.index);
        assert_ne!(again.generation, gone.generation);
        assert_eq!(tree.len(), count);
        Ok(())
    }
}
