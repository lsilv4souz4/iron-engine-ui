//! The flexbox algorithm.
//!
//! The structure follows Yoga's `CalculateLayout` (flex basis, lines,
//! flexible lengths, main-axis justification, cross-axis alignment, final
//! size). Where Yoga deviates from the CSS Flexible Box Layout specification
//! the specification wins, so results match the browser:
//! - flexible lengths are resolved with the specification's loop
//!   (§9.7), not Yoga's two fixed passes;
//! - shrinking is weighted by the inner (content-box) flex base size;
//! - a content-sized flex basis is the max-content size, uncapped.

use crate::edges::{Edges, PhysicalEdge};
use crate::length::{Length, Size, SizeKeyword};
use crate::stored_style::NodeStyle;
use crate::style::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, FlexDirection, FlexWrap,
    JustifyContent, Overflow, PositionType,
};
use crate::tree::{Layout, LayoutError, LayoutTree, NodeId};

/// Space a node may use on one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AvailableSpace {
    /// A definite amount of space, in points.
    Definite(f32),
    /// As much as the content wants.
    MaxContent,
    /// As little as the content allows.
    MinContent,
}

impl AvailableSpace {
    /// The amount, when definite.
    pub fn definite(self) -> Option<f32> {
        match self {
            Self::Definite(v) if v.is_finite() => Some(v),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Sides {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Sides {
    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    pub fn get(self, side: PhysicalEdge) -> f32 {
        match side {
            PhysicalEdge::Left => self.left,
            PhysicalEdge::Top => self.top,
            PhysicalEdge::Right => self.right,
            PhysicalEdge::Bottom => self.bottom,
        }
    }
}

fn resolve_lengths(edges: &Edges<Length>, dir: Direction, base: Option<f32>) -> Sides {
    let base = base.unwrap_or(f32::NAN);
    let get = |side| {
        edges
            .resolve(side, dir)
            .resolve(base)
            .unwrap_or(0.0)
            .max(0.0)
    };
    Sides {
        left: get(PhysicalEdge::Left),
        top: get(PhysicalEdge::Top),
        right: get(PhysicalEdge::Right),
        bottom: get(PhysicalEdge::Bottom),
    }
}

pub(crate) fn resolve_border(edges: &Edges<Option<f32>>, dir: Direction) -> Sides {
    let get = |side| edges.resolve(side, dir).unwrap_or(0.0).max(0.0);
    Sides {
        left: get(PhysicalEdge::Left),
        top: get(PhysicalEdge::Top),
        right: get(PhysicalEdge::Right),
        bottom: get(PhysicalEdge::Bottom),
    }
}

/// Margins, with which sides are `auto`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Margins {
    pub sides: Sides,
    pub auto_left: bool,
    pub auto_top: bool,
    pub auto_right: bool,
    pub auto_bottom: bool,
}

pub(crate) fn resolve_margins(style: &NodeStyle, dir: Direction, base: Option<f32>) -> Margins {
    let base_v = base.unwrap_or(f32::NAN);
    let one = |side| {
        let len = style.rare.margin.resolve(side, dir);
        (len.resolve(base_v).unwrap_or(0.0), len.is_auto())
    };
    let (left, auto_left) = one(PhysicalEdge::Left);
    let (top, auto_top) = one(PhysicalEdge::Top);
    let (right, auto_right) = one(PhysicalEdge::Right);
    let (bottom, auto_bottom) = one(PhysicalEdge::Bottom);
    Margins {
        sides: Sides {
            left,
            top,
            right,
            bottom,
        },
        auto_left,
        auto_top,
        auto_right,
        auto_bottom,
    }
}

pub(crate) fn resolve_direction(own: Direction, inherited: Direction) -> Direction {
    match own {
        Direction::Inherit => match inherited {
            Direction::Inherit => Direction::Ltr,
            other => other,
        },
        other => other,
    }
}

/// Where a node with size keywords is being sized.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KeywordSpace {
    /// Percentage bases (the containing block).
    pub parent: Size<Option<f32>>,
    /// Space for the node's border box (its margins already taken off).
    pub available: Size<AvailableSpace>,
    /// Direction the node inherits.
    pub inherited: Direction,
    /// Own sizes already ignored by the caller (the content measures).
    pub ignore: Size<bool>,
}

/// Turns the `width`/`height` keywords of `style` into border-box
/// sizes in `bounds.size`, except on the axes in `skip`. The width goes
/// first, so a `height` keyword is measured at that width.
#[cold]
#[inline(never)]
pub(crate) fn resolve_size_keywords(
    tree: &mut LayoutTree,
    id: NodeId,
    style: &NodeStyle,
    bounds: &mut Bounds,
    space: KeywordSpace,
    skip: Size<bool>,
) -> Result<(), LayoutError> {
    if let (Some(keyword), false) = (style.size_keywords.width, skip.width) {
        let limit = style.size.width;
        let size = keyword_extent(
            tree,
            id,
            style,
            keyword,
            limit,
            true,
            bounds.size.height,
            space,
        )?;
        bounds.size.width = size;
    }
    if let (Some(keyword), false) = (style.size_keywords.height, skip.height) {
        let limit = style.size.height;
        let size = keyword_extent(
            tree,
            id,
            style,
            keyword,
            limit,
            false,
            bounds.size.width,
            space,
        )?;
        bounds.size.height = size;
    }
    Ok(())
}

/// The border-box size a keyword gives on one axis (`horizontal`),
/// with `limit` the length of the same property (the limit of
/// `fit-content(<limit>)`) and `other` the size already known on the other
/// axis, or `None` for `stretch` without a definite space (it then behaves
/// as `auto`).
#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn keyword_extent(
    tree: &mut LayoutTree,
    id: NodeId,
    style: &NodeStyle,
    keyword: SizeKeyword,
    limit: Length,
    horizontal: bool,
    other: Option<f32>,
    space: KeywordSpace,
) -> Result<Option<f32>, LayoutError> {
    let along = |s: Size<AvailableSpace>| if horizontal { s.width } else { s.height };
    let room = along(space.available);
    if let SizeKeyword::Stretch = keyword {
        return Ok(room.definite());
    }
    // The content measured on this axis, its own size there ignored.
    let measure = |tree: &mut LayoutTree, mode: AvailableSpace| -> Result<f32, LayoutError> {
        let (known, available, ignore) = if horizontal {
            (
                Size::new(None, other),
                Size::new(mode, space.available.height),
                Size::new(true, space.ignore.height),
            )
        } else {
            (
                Size::new(other, None),
                Size::new(space.available.width, mode),
                Size::new(space.ignore.width, true),
            )
        };
        let size = compute_with(
            tree,
            id,
            known,
            space.parent,
            available,
            false,
            space.inherited,
            ignore,
        )?;
        Ok(if horizontal { size.width } else { size.height })
    };
    let limit = match keyword {
        SizeKeyword::MinContent => return measure(tree, AvailableSpace::MinContent).map(Some),
        SizeKeyword::MaxContent => return measure(tree, AvailableSpace::MaxContent).map(Some),
        SizeKeyword::FitContentLimit => {
            let dir = resolve_direction(style.direction, space.inherited);
            let pb = padding_border(style, dir, space.parent.width);
            let (base, pb) = if horizontal {
                (space.parent.width, pb.horizontal())
            } else {
                (space.parent.height, pb.vertical())
            };
            border_box(style, limit, base, pb).map(AvailableSpace::Definite)
        }
        _ => None,
    };
    let room = limit.unwrap_or(room);
    let least = measure(tree, AvailableSpace::MinContent)?;
    let most = measure(tree, AvailableSpace::MaxContent)?;
    Ok(Some(match room {
        AvailableSpace::Definite(r) => most.min(r.max(least)),
        AvailableSpace::MinContent => least,
        AvailableSpace::MaxContent => most,
    }))
}

/// The leading space, in flex-start terms, of content aligned to the
/// writing-mode `start` (the fallback of a `safe` alignment that overflows):
/// none when `start` is the flex-start side, all the (negative) free space
/// when it is the other one.
fn safe_leading(free: f32, flex_start_is_start: bool) -> f32 {
    if flex_start_is_start {
        0.0
    } else {
        free
    }
}

pub(crate) fn clamp(value: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    let mut v = value;
    if let Some(max) = max {
        v = v.min(max);
    }
    if let Some(min) = min {
        v = v.max(min);
    }
    v
}

/// Padding plus border of a node, for its own box sizes.
pub(crate) fn padding_border(
    style: &NodeStyle,
    dir: Direction,
    parent_width: Option<f32>,
) -> Sides {
    let pad = resolve_lengths(&style.rare.padding, dir, parent_width);
    let bor = resolve_border(&style.rare.border, dir);
    Sides {
        left: pad.left + bor.left,
        top: pad.top + bor.top,
        right: pad.right + bor.right,
        bottom: pad.bottom + bor.bottom,
    }
}

/// A style length as a border-box size.
fn border_box(style: &NodeStyle, len: Length, base: Option<f32>, pb: f32) -> Option<f32> {
    len.resolve(base.unwrap_or(f32::NAN))
        .map(|v| match style.box_sizing {
            BoxSizing::BorderBox => v,
            BoxSizing::ContentBox => v + pb,
        })
}

/// Box sizes of a node in border-box terms.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bounds {
    pub size: Size<Option<f32>>,
    pub min: Size<Option<f32>>,
    pub max: Size<Option<f32>>,
    pub pb: Sides,
    /// The axis has a content keyword (`min-content`, `max-content`,
    /// `fit-content`): the node is sized by its content there, never
    /// stretched by its parent, even while `size` is still `None`.
    pub keyword: Size<bool>,
}

impl Bounds {
    pub fn of(style: &NodeStyle, dir: Direction, parent: Size<Option<f32>>) -> Self {
        let pb = padding_border(style, dir, parent.width);
        let (h, v) = (pb.horizontal(), pb.vertical());
        let content_keyword =
            |k: Option<SizeKeyword>| k.is_some_and(|k| !matches!(k, SizeKeyword::Stretch));
        // A keyword wins over the length, which then holds at most the limit
        // of `fit-content(<limit>)`: not a size.
        let length =
            |len: Length, k: Option<SizeKeyword>| if k.is_some() { Length::Auto } else { len };
        let (kw_w, kw_h) = (style.size_keywords.width, style.size_keywords.height);
        Self {
            keyword: Size::new(
                content_keyword(style.size_keywords.width),
                content_keyword(style.size_keywords.height),
            ),
            size: Size::new(
                border_box(style, length(style.size.width, kw_w), parent.width, h),
                border_box(style, length(style.size.height, kw_h), parent.height, v),
            ),
            min: Size::new(
                border_box(style, style.min_size.width, parent.width, h),
                border_box(style, style.min_size.height, parent.height, v),
            ),
            max: Size::new(
                border_box(style, style.max_size.width, parent.width, h),
                border_box(style, style.max_size.height, parent.height, v),
            ),
            pb,
        }
    }

    pub fn clamp_width(&self, w: f32) -> f32 {
        clamp(w, self.min.width, self.max.width).max(self.pb.horizontal())
    }

    pub fn clamp_height(&self, h: f32) -> f32 {
        clamp(h, self.min.height, self.max.height).max(self.pb.vertical())
    }
}

/// One flex item while its container is laid out.
/// Vectors a container needs while it is laid out, kept by the tree and
/// handed from one container to the next: laying out a tree of many small
/// containers allocates nothing once they have grown. One vector per
/// nesting level in use, so each kind is a stack.
#[derive(Debug, Default)]
pub(crate) struct Buffers {
    ids: Vec<Vec<NodeId>>,
    items: Vec<Vec<Item>>,
    lines: Vec<Vec<Line>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Item {
    id: NodeId,
    /// What the container reads of the item's style after it is built (a
    /// whole `Style` here would be copied and carried for every item).
    align: AlignItems,
    /// No children, not a grid and no size keyword: laying it out at a
    /// known size only confirms that size.
    plain_leaf: bool,
    safe_align_self: bool,
    relative: bool,
    clips: bool,
    has_aspect_ratio: bool,
    flex_grow: f32,
    flex_shrink: f32,
    bounds: Bounds,
    /// Border-box flex base size.
    basis: f32,
    /// Clamped flex base size.
    hypothetical: f32,
    /// Main size being resolved, then the final one.
    target: f32,
    frozen: bool,
    /// Automatic minimum main size, once needed.
    auto_min: Option<f32>,
    /// The flex base size came from `flex-basis` (a length or a keyword),
    /// not from the item's own size or content: only then can it be
    /// smaller than the automatic minimum.
    basis_from_flex_basis: bool,
    /// Cross size and space the item is measured with (the automatic
    /// minimum is measured with them too).
    measure_cross: Option<f32>,
    cross_avail: AvailableSpace,
    cross: f32,
    margin_main_start: f32,
    margin_main_end: f32,
    margin_cross_start: f32,
    margin_cross_end: f32,
    auto_main_start: bool,
    auto_main_end: bool,
    auto_cross_start: bool,
    auto_cross_end: bool,
    /// Distance from the cross start (margin included) to the baseline, for
    /// baseline-aligned items of a row.
    baseline: f32,
}

/// One flex line: a range of items, its cross size and its offset.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Line {
    start: usize,
    end: usize,
    cross: f32,
    offset: f32,
    /// Largest distance from a baseline-aligned item's cross start (margin
    /// included) to its baseline.
    ascent: f32,
}

impl Line {
    fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            cross: 0.0,
            offset: 0.0,
            ascent: 0.0,
        }
    }
}

/// Axis bookkeeping of a flex container.
#[derive(Debug, Clone, Copy)]
struct Axes {
    row: bool,
    /// Main-start is the physical low side (left or top).
    main_start_low: bool,
    /// Cross-start is the physical low side.
    cross_start_low: bool,
    /// The writing-mode `start` of the main axis (what a `safe`
    /// alignment falls back to) is on the same side as main-start.
    main_start_is_start: bool,
    /// Same for the cross axis.
    cross_start_is_start: bool,
}

impl Axes {
    fn of(direction: FlexDirection, wrap: FlexWrap, dir: Direction) -> Self {
        let rtl = matches!(dir, Direction::Rtl);
        let row = direction.is_row();
        let main_start_low = match direction {
            FlexDirection::Row => !rtl,
            FlexDirection::RowReverse => rtl,
            FlexDirection::Column => true,
            FlexDirection::ColumnReverse => false,
        };
        let cross_logical_low = if row { true } else { !rtl };
        let cross_start_low = cross_logical_low != (wrap == FlexWrap::WrapReverse);
        let main_logical_low = if row { !rtl } else { true };
        Self {
            row,
            main_start_low,
            cross_start_low,
            main_start_is_start: main_logical_low == main_start_low,
            cross_start_is_start: cross_logical_low == cross_start_low,
        }
    }

    fn main<T>(self, size: Size<T>) -> T {
        if self.row {
            size.width
        } else {
            size.height
        }
    }

    fn cross<T>(self, size: Size<T>) -> T {
        if self.row {
            size.height
        } else {
            size.width
        }
    }

    fn size<T>(self, main: T, cross: T) -> Size<T> {
        if self.row {
            Size::new(main, cross)
        } else {
            Size::new(cross, main)
        }
    }

    fn main_sides(self) -> (PhysicalEdge, PhysicalEdge) {
        match (self.row, self.main_start_low) {
            (true, true) => (PhysicalEdge::Left, PhysicalEdge::Right),
            (true, false) => (PhysicalEdge::Right, PhysicalEdge::Left),
            (false, true) => (PhysicalEdge::Top, PhysicalEdge::Bottom),
            (false, false) => (PhysicalEdge::Bottom, PhysicalEdge::Top),
        }
    }

    fn cross_sides(self) -> (PhysicalEdge, PhysicalEdge) {
        match (self.row, self.cross_start_low) {
            (true, true) => (PhysicalEdge::Top, PhysicalEdge::Bottom),
            (true, false) => (PhysicalEdge::Bottom, PhysicalEdge::Top),
            (false, true) => (PhysicalEdge::Left, PhysicalEdge::Right),
            (false, false) => (PhysicalEdge::Right, PhysicalEdge::Left),
        }
    }
}

fn margin_auto(m: &Margins, side: PhysicalEdge) -> bool {
    match side {
        PhysicalEdge::Left => m.auto_left,
        PhysicalEdge::Top => m.auto_top,
        PhysicalEdge::Right => m.auto_right,
        PhysicalEdge::Bottom => m.auto_bottom,
    }
}

/// True for a node with nothing inside to lay out: no children, not a grid,
/// no size keyword, and no percentage in its padding or margins (the layout
/// call is what keeps the width those are of, for `resolved_edges`). Laid out at a known size, such a node only confirms
/// that size, so its container sets its box and skips the call.
pub(crate) fn is_plain_leaf(
    tree: &LayoutTree,
    id: NodeId,
    style: &NodeStyle,
) -> Result<bool, LayoutError> {
    Ok(style.display != Display::Grid
        && style.size_keywords.width.is_none()
        && style.size_keywords.height.is_none()
        && tree.bare_leaf(id)?)
}

/// Lays out the tree from `root`.
pub(crate) fn compute_root(
    tree: &mut LayoutTree,
    root: NodeId,
    available: Size<AvailableSpace>,
) -> Result<(), LayoutError> {
    let style = tree.shared_style(root)?;
    let dir = resolve_direction(style.direction, tree.root_direction());
    let parent = Size::new(available.width.definite(), available.height.definite());
    let margin = resolve_margins(&style, dir, parent.width);
    let inner_available = Size::new(
        shrink_available(available.width, margin.sides.horizontal()),
        shrink_available(available.height, margin.sides.vertical()),
    );
    let size = compute(
        tree,
        root,
        Size::new(None, None),
        parent,
        inner_available,
        true,
        dir,
    )?;
    // A positioned root moves by its insets, like Yoga.
    let (dx, dy) = if style.position_type == PositionType::Static {
        (0.0, 0.0)
    } else {
        relative_offset(&style, dir, parent)
    };
    tree.set_layout(
        root,
        Layout {
            x: margin.sides.left + dx,
            y: margin.sides.top + dy,
            width: size.width,
            height: size.height,
        },
    )?;
    if style.position_type == PositionType::Static {
        let border = resolve_border(&style.rare.border, dir);
        layout_absolute_descendants(tree, root, size, border, root, (0.0, 0.0), dir)?;
    }
    let scale = tree.point_scale_factor();
    tree.begin_run();
    round_to_pixel_grid(tree, root, 0.0, 0.0, scale)?;
    tree.set_rounded_scale(scale);
    tree.stats_mut().passes += 1;
    tree.mark_all_clean();
    Ok(())
}

pub(crate) fn shrink_available(space: AvailableSpace, by: f32) -> AvailableSpace {
    match space {
        AvailableSpace::Definite(v) => AvailableSpace::Definite((v - by).max(0.0)),
        other => other,
    }
}

/// Gives a hidden node, and all inside it, an empty box. What they cached as
/// their last layout no longer describes them: shown again, they have to be
/// placed again.
pub(crate) fn zero_subtree(tree: &mut LayoutTree, id: NodeId) -> Result<(), LayoutError> {
    tree.set_layout(id, Layout::default())?;
    tree.forget_own_layout(id)?;
    let children = tree.children(id)?.to_vec();
    for child in children {
        zero_subtree(tree, child)?;
    }
    Ok(())
}

/// Sizes a node (border box) and, with `perform`, positions its children.
/// `known` is a size the parent imposes; `parent` the percentage bases.
pub(crate) fn compute(
    tree: &mut LayoutTree,
    id: NodeId,
    known: Size<Option<f32>>,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    perform: bool,
    inherited: Direction,
) -> Result<Size<f32>, LayoutError> {
    compute_with(
        tree,
        id,
        known,
        parent,
        available,
        perform,
        inherited,
        Size::new(false, false),
    )
}

/// [`compute`] that can ignore the node's own `width`/`height`, to measure
/// the size of its content alone (the content size suggestion of §4.5).
#[allow(clippy::too_many_arguments)]
fn compute_with(
    tree: &mut LayoutTree,
    id: NodeId,
    known: Size<Option<f32>>,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    perform: bool,
    inherited: Direction,
    ignore_own_size: Size<bool>,
) -> Result<Size<f32>, LayoutError> {
    // The percentage base only matters to a node whose own style uses
    // percentages; leaving it out of the key otherwise lets the passes of
    // the parent (sizing, then layout) share results.
    // Borrowed, not copied: this runs on every call, cache hits included.
    let (percentages, block_min_differs) = tree.key_flags(id)?;
    // Leaving out a size the node does not have changes nothing (an
    // `auto` side with no keyword is `None` either way), so the question is
    // the one without it, and so is its cache entry. A column of auto height
    // asked "how tall without your height?" (the content size suggestion of
    // its parent) went over all its items again for the same answer.
    let ignore_own_size = {
        let style = tree.stored_style(id)?;
        let own = |ignore: bool, size: Length, keyword: bool| {
            ignore && !(size == Length::Auto && !keyword)
        };
        Size::new(
            own(
                ignore_own_size.width,
                style.size.width,
                style.size_keywords.width.is_some(),
            ),
            own(
                ignore_own_size.height,
                style.size.height,
                style.size_keywords.height.is_some(),
            ),
        )
    };
    // A min-content height asks what a max-content height asks, except of
    // the containers that react to the room they get: one question, one
    // cache entry, and the subtree is measured once instead of twice.
    let available = if !block_min_differs && available.height == AvailableSpace::MinContent {
        Size::new(available.width, AvailableSpace::MaxContent)
    } else {
        available
    };
    let key = crate::cache::CacheKey {
        known,
        available,
        parent: if percentages {
            parent
        } else {
            Size::new(None, None)
        },
        direction: inherited,
        ignore_own_size,
    };
    if let Some(size) = tree.cache_get(id, &key, perform)? {
        tree.stats_mut().cache_hits += 1;
        return Ok(size);
    }
    // "How wide at this height?" is "how wide?" for a node in whose
    // subtree no height becomes a width: the answer to the second,
    // with the imposed height. In nested rows and columns the first was two
    // questions in five, each one a pass over the children.
    if !perform
        && known.width.is_none()
        && !ignore_own_size.width
        && !ignore_own_size.height
        && !tree.cache_is_off()
    {
        if let Some(height) = known.height {
            if tree.width_ignores_height(id)? {
                let free = compute_with(
                    tree,
                    id,
                    Size::new(None, None),
                    parent,
                    Size::new(available.width, AvailableSpace::MaxContent),
                    false,
                    inherited,
                    ignore_own_size,
                )?;
                let style = tree.stored_style(id)?;
                let dir = resolve_direction(style.direction, inherited);
                let height = Bounds::of(style, dir, parent).clamp_height(height);
                let size = Size::new(free.width, height);
                tree.cache_store(id, key, size, false)?;
                return Ok(size);
            }
        }
    }
    tree.stats_mut().nodes_computed += 1;
    let size = compute_uncached(
        tree,
        id,
        known,
        parent,
        available,
        perform,
        inherited,
        ignore_own_size,
    )?;
    tree.cache_store(id, key, size, perform)?;
    Ok(size)
}

#[allow(clippy::too_many_arguments)]
fn compute_uncached(
    tree: &mut LayoutTree,
    id: NodeId,
    known: Size<Option<f32>>,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    perform: bool,
    inherited: Direction,
    ignore_own_size: Size<bool>,
) -> Result<Size<f32>, LayoutError> {
    let style = tree.shared_style(id)?;
    let dir = resolve_direction(style.direction, inherited);
    if style.display == Display::None {
        if perform {
            zero_subtree(tree, id)?;
        }
        return Ok(Size::new(0.0, 0.0));
    }
    let mut bounds = Bounds::of(&style, dir, parent);
    if ignore_own_size.width {
        bounds.size.width = None;
    }
    if ignore_own_size.height {
        bounds.size.height = None;
    }
    // A size keyword becomes a size here, where the available
    // space the node is laid out in is known.
    let keywords = style.size_keywords;
    if keywords.width.is_some() || keywords.height.is_some() {
        let skip = Size::new(
            ignore_own_size.width || known.width.is_some(),
            ignore_own_size.height || known.height.is_some(),
        );
        resolve_size_keywords(
            tree,
            id,
            &style,
            &mut bounds,
            KeywordSpace {
                parent,
                available,
                inherited,
                ignore: ignore_own_size,
            },
            skip,
        )?;
    }
    let mut known = Size::new(
        known
            .width
            .or(bounds.size.width)
            .map(|w| bounds.clamp_width(w)),
        known
            .height
            .or(bounds.size.height)
            .map(|h| bounds.clamp_height(h)),
    );
    // aspect-ratio: a definite side gives the other one.
    if let Some(ratio) = style.aspect_ratio.filter(|r| r.is_finite() && *r > 0.0) {
        // A side the parent imposed (stretch) also respects the other
        // side's min/max, carried through the ratio (CSS Sizing 4 §5.1).
        let transfer = |value: f32, min: Option<f32>, max: Option<f32>, scale: f32| {
            clamp(value, min.map(|m| m * scale), max.map(|m| m * scale))
        };
        match (known.width, known.height) {
            (Some(w), None) => {
                let w = if bounds.size.width.is_none() {
                    bounds.clamp_width(transfer(w, bounds.min.height, bounds.max.height, ratio))
                } else {
                    w
                };
                known.width = Some(w);
                known.height = Some(bounds.clamp_height(w / ratio));
            }
            (None, Some(h)) => {
                let h = if bounds.size.height.is_none() {
                    bounds.clamp_height(transfer(
                        h,
                        bounds.min.width,
                        bounds.max.width,
                        1.0 / ratio,
                    ))
                } else {
                    h
                };
                known.height = Some(h);
                known.width = Some(bounds.clamp_width(h * ratio));
            }
            _ => {}
        }
    }
    if tree.has_measure(id)? {
        // A measured leaf: content size from the measure, in content-box
        // terms, then padding and border around it.
        if let (Some(w), Some(h)) = (known.width, known.height) {
            return Ok(Size::new(w, h));
        }
        let (pb_h, pb_v) = (bounds.pb.horizontal(), bounds.pb.vertical());
        let inner_known = Size::new(
            known.width.map(|w| (w - pb_h).max(0.0)),
            known.height.map(|h| (h - pb_v).max(0.0)),
        );
        // Like Yoga, the room handed to the measure never exceeds the
        // maximum size: an unbounded axis becomes "at most the maximum".
        let cap = |space: AvailableSpace, max: Option<f32>, pb: f32| match (space, max) {
            (AvailableSpace::Definite(a), Some(m)) => {
                AvailableSpace::Definite(a.min((m - pb).max(0.0)))
            }
            (AvailableSpace::MaxContent, Some(m)) => AvailableSpace::Definite((m - pb).max(0.0)),
            (other, _) => other,
        };
        let inner_available = Size::new(
            match known.width {
                Some(w) => AvailableSpace::Definite((w - pb_h).max(0.0)),
                None => cap(
                    shrink_available(available.width, pb_h),
                    bounds.max.width,
                    pb_h,
                ),
            },
            match known.height {
                Some(h) => AvailableSpace::Definite((h - pb_v).max(0.0)),
                None => cap(
                    shrink_available(available.height, pb_v),
                    bounds.max.height,
                    pb_v,
                ),
            },
        );
        let mut content = tree
            .call_measure(id, inner_known, inner_available)?
            .unwrap_or(Size::new(0.0, 0.0));
        let mut width = known
            .width
            .unwrap_or_else(|| bounds.clamp_width(content.width + pb_h));
        // A minimum (or maximum) width that changed the box changes the
        // room of the content: it is measured again at the width it really
        // gets, so the height is the one of the content wrapped there (CSS;
        // Yoga keeps the height measured at the other width).
        if known.width.is_none() && (width - (content.width + pb_h)).abs() > 0.0001 {
            let inner_width = (width - pb_h).max(0.0);
            content = tree
                .call_measure(
                    id,
                    Size::new(Some(inner_width), inner_known.height),
                    Size::new(
                        AvailableSpace::Definite(inner_width),
                        inner_available.height,
                    ),
                )?
                .unwrap_or(content);
        }
        let mut height = known
            .height
            .unwrap_or_else(|| bounds.clamp_height(content.height + pb_v));
        if let Some(ratio) = style.aspect_ratio.filter(|r| r.is_finite() && *r > 0.0) {
            if known.height.is_none() {
                height = bounds.clamp_height(width / ratio);
            } else if known.width.is_none() {
                width = bounds.clamp_width(height * ratio);
            }
        }
        return Ok(Size::new(width, height));
    }
    let mut children = tree.buffers().ids.pop().unwrap_or_default();
    children.clear();
    tree.flow_children(id, &mut children)?;
    if perform {
        tree.place_contents(id)?;
    }
    if children.is_empty() && style.display != Display::Grid {
        tree.buffers().ids.push(children);
        let mut width = known
            .width
            .unwrap_or_else(|| bounds.clamp_width(bounds.pb.horizontal()));
        let mut height = known
            .height
            .unwrap_or_else(|| bounds.clamp_height(bounds.pb.vertical()));
        // With no side imposed, a minimum that gave the empty box a size on
        // one axis gives it the other through the ratio (the width first,
        // as in CSS, where the inline size is resolved before the block).
        if let (None, None, Some(ratio)) = (
            known.width,
            known.height,
            style.aspect_ratio.filter(|r| r.is_finite() && *r > 0.0),
        ) {
            if width > bounds.pb.horizontal() {
                height = bounds.clamp_height(width / ratio);
            } else if height > bounds.pb.vertical() {
                width = bounds.clamp_width(height * ratio);
            }
        }
        return Ok(Size::new(width, height));
    }
    if style.display == Display::Grid {
        let size = crate::grid::grid_container(
            tree, id, &style, dir, &bounds, &children, known, known, available, perform,
        );
        tree.buffers().ids.push(children);
        return size;
    }
    // Percentage gaps resolve only against a size that was definite before
    // this node sized itself (Chrome keeps them at 0 otherwise).
    let gap_base = known;
    let needs_sizing = perform && (known.width.is_none() || known.height.is_none());
    let size = flex_container(
        tree,
        id,
        &style,
        dir,
        &bounds,
        &children,
        known,
        gap_base,
        available,
        perform && !needs_sizing,
    )
    .and_then(|size| {
        if !needs_sizing {
            return Ok(size);
        }
        // A container sized under a min-content width is not flexed while
        // that width is found: its items stay at their base sizes, and the
        // height that comes out belongs to them, not to the items in the
        // width just found. The height is taken again with that width
        // known, so the box and what is laid out in it are one layout.
        let size = if known.width.is_none() && available.width == AvailableSpace::MinContent {
            let known = Size::new(Some(size.width), known.height);
            flex_container(
                tree, id, &style, dir, &bounds, &children, known, gap_base, available, false,
            )?
        } else {
            size
        };
        // Sized first; now the children are laid out against the final
        // size, so their percentages resolve.
        let known = Size::new(Some(size.width), Some(size.height));
        flex_container(
            tree, id, &style, dir, &bounds, &children, known, gap_base, available, true,
        )
    });
    tree.buffers().ids.push(children);
    size
}

/// What a flex container has worked out before it looks at its children:
/// its axes, the room it has on each one and what its items resolve their
/// percentages against. Handed to the phases of [`flex_container`].
#[derive(Clone, Copy)]
struct FlexSetup<'a> {
    id: NodeId,
    style: &'a NodeStyle,
    dir: Direction,
    axes: Axes,
    main_start_side: PhysicalEdge,
    main_end_side: PhysicalEdge,
    cross_start_side: PhysicalEdge,
    cross_end_side: PhysicalEdge,
    /// Padding and border on the cross axis, both sides.
    pb_cross: f32,
    known_cross: Option<f32>,
    avail_main: AvailableSpace,
    avail_cross: AvailableSpace,
    definite_main: Option<f32>,
    /// The inner size the children resolve percentages against.
    child_parent: Size<Option<f32>>,
    single_line: bool,
    perform: bool,
}

/// Adds the flex item of one child to `items` (CSS Flexbox §9.2): its
/// margins, its limits and its flex base size, measuring the child when the
/// size is its content's. A child that is not an item (`display: none`,
/// absolutely positioned) adds nothing. The item is built in place: it is
/// large, and returning it would copy it for every child.
// One caller: inlined, the phase costs what it cost inside it.
#[inline(always)]
fn flex_item(
    tree: &mut LayoutTree,
    child: NodeId,
    setup: &FlexSetup,
    items: &mut Vec<Item>,
) -> Result<(), LayoutError> {
    let FlexSetup {
        style,
        dir,
        axes,
        main_start_side,
        main_end_side,
        cross_start_side,
        cross_end_side,
        pb_cross,
        known_cross,
        avail_main,
        avail_cross,
        definite_main,
        child_parent,
        single_line,
        perform,
        ..
    } = *setup;
    let inner = |outer: Option<f32>, pb: f32| outer.map(|v| (v - pb).max(0.0));
    let child_style = tree.shared_style(child)?;
    if child_style.display == Display::None {
        if perform {
            zero_subtree(tree, child)?;
        }
        return Ok(());
    }
    if child_style.position_type == PositionType::Absolute {
        return Ok(());
    }
    let child_dir = resolve_direction(child_style.direction, dir);
    let margin = resolve_margins(&child_style, child_dir, child_parent.width);
    let child_bounds = Bounds::of(&child_style, child_dir, child_parent);
    let margin_main_start = margin.sides.get(main_start_side);
    let margin_main_end = margin.sides.get(main_end_side);
    let margin_cross_start = margin.sides.get(cross_start_side);
    let margin_cross_end = margin.sides.get(cross_end_side);
    let auto_cross_start = margin_auto(&margin, cross_start_side);
    let auto_cross_end = margin_auto(&margin, cross_end_side);
    let pb_item_main = axes.main(Size::new(
        child_bounds.pb.horizontal(),
        child_bounds.pb.vertical(),
    ));

    // Cross size to measure with: stretched items get the line's size
    // when the container's cross size is known.
    let align = align_of(&child_style, style.align_items);
    let stretch_cross = if single_line
        && align == AlignItems::Stretch
        && axes.cross(child_bounds.size).is_none()
        && !axes.cross(child_bounds.keyword)
        && !auto_cross_start
        && !auto_cross_end
    {
        inner(known_cross, pb_cross).map(|c| (c - margin_cross_start - margin_cross_end).max(0.0))
    } else {
        None
    };
    let measure_cross = axes.cross(child_bounds.size).or(stretch_cross);
    let cross_avail = shrink_available(avail_cross, margin_cross_start + margin_cross_end);

    // The main size keyword (`width` in a row) and a
    // `flex-basis` keyword are sized against the room the line offers.
    let main_room = shrink_available(avail_main, margin_main_start + margin_main_end);
    let keyword_space = KeywordSpace {
        parent: child_parent,
        available: axes.size(main_room, cross_avail),
        inherited: dir,
        ignore: Size::new(false, false),
    };
    let main_keyword = if axes.row {
        child_style.size_keywords.width
    } else {
        child_style.size_keywords.height
    };
    let basis_keyword = match child_style.size_keywords.flex_basis {
        // `flex-basis: stretch` is the content size, as Yoga lays it out.
        Some(SizeKeyword::Stretch) => None,
        Some(keyword) => keyword_extent(
            tree,
            child,
            &child_style,
            keyword,
            child_style.flex_basis,
            axes.row,
            measure_cross,
            keyword_space,
        )?,
        None => None,
    };
    let basis = match child_style
        .flex_basis
        .resolve(definite_main.unwrap_or(f32::NAN))
        .filter(|_| child_style.size_keywords.flex_basis.is_none())
    {
        Some(b) => match child_style.box_sizing {
            BoxSizing::BorderBox => b,
            BoxSizing::ContentBox => b + pb_item_main,
        },
        None if basis_keyword.is_some() => basis_keyword.unwrap_or(0.0),
        None => match axes.main(child_bounds.size) {
            Some(size) => size,
            None => {
                let main_mode = match (main_keyword, avail_main) {
                    // `fit-content` and `stretch` need the real room.
                    (
                        Some(
                            SizeKeyword::FitContent
                            | SizeKeyword::FitContentLimit
                            | SizeKeyword::Stretch,
                        ),
                        _,
                    ) => main_room,
                    (_, AvailableSpace::MinContent) => AvailableSpace::MinContent,
                    _ => AvailableSpace::MaxContent,
                };
                let measured = compute(
                    tree,
                    child,
                    axes.size(None, measure_cross),
                    child_parent,
                    axes.size(main_mode, cross_avail),
                    false,
                    dir,
                )?;
                axes.main(measured)
            }
        },
    };
    let (min_main, max_main) = (axes.main(child_bounds.min), axes.main(child_bounds.max));
    let hypothetical = clamp(basis, min_main, max_main).max(pb_item_main);
    items.push(Item {
        id: child,
        align,
        plain_leaf: is_plain_leaf(tree, child, &child_style)?,
        safe_align_self: child_style.safe.align_self,
        relative: child_style.position_type == PositionType::Relative,
        clips: !matches!(child_style.overflow, Overflow::Visible | Overflow::Auto),
        has_aspect_ratio: child_style.aspect_ratio.is_some(),
        flex_grow: child_style.flex_grow,
        flex_shrink: child_style.flex_shrink,
        bounds: child_bounds,
        basis: basis.max(pb_item_main),
        hypothetical,
        target: hypothetical,
        frozen: false,
        auto_min: None,
        basis_from_flex_basis: basis_keyword.is_some()
            || (child_style.size_keywords.flex_basis.is_none()
                && child_style
                    .flex_basis
                    .resolve(definite_main.unwrap_or(f32::NAN))
                    .is_some()),
        measure_cross,
        cross_avail,
        cross: 0.0,
        margin_main_start,
        margin_main_end,
        margin_cross_start,
        margin_cross_end,
        auto_main_start: margin_auto(&margin, main_start_side),
        auto_main_end: margin_auto(&margin, main_end_side),
        auto_cross_start,
        auto_cross_end,
        baseline: 0.0,
    });
    Ok(())
}

/// The cross size of each line (CSS Flexbox §9.4, step 8): the largest
/// outer cross size of its items; in a row, baseline-aligned items share
/// the line's largest ascent and descent.
// One caller: inlined, the phase costs what it cost inside it.
#[inline(always)]
fn line_cross_sizes(
    tree: &mut LayoutTree,
    setup: &FlexSetup,
    items: &mut [Item],
    lines: &mut [Line],
) -> Result<(), LayoutError> {
    let FlexSetup {
        id,
        dir,
        axes,
        child_parent,
        perform,
        ..
    } = *setup;
    for line in lines.iter_mut() {
        let mut ascent = 0.0_f32;
        let mut descent = 0.0_f32;
        let mut other = 0.0_f32;
        let Some(slice) = items.get_mut(line.start..line.end) else {
            continue;
        };
        for item in slice.iter_mut() {
            let outer = item.cross + item.margin_cross_start + item.margin_cross_end;
            let baseline_aligned = axes.row
                && item.align == AlignItems::Baseline
                && !item.auto_cross_start
                && !item.auto_cross_end;
            if baseline_aligned {
                let size = axes.size(item.target, item.cross);
                compute(
                    tree,
                    item.id,
                    Size::new(Some(size.width), Some(size.height)),
                    child_parent,
                    Size::new(
                        AvailableSpace::Definite(size.width),
                        AvailableSpace::Definite(size.height),
                    ),
                    true,
                    dir,
                )?;
                tree.set_layout(
                    item.id,
                    Layout {
                        x: 0.0,
                        y: 0.0,
                        width: size.width,
                        height: size.height,
                    },
                )?;
                item.baseline = item.margin_cross_start + first_baseline(tree, item.id)?;
                if !perform {
                    // The item was laid out for this measure only.
                    tree.forget_layout(id)?;
                }
                ascent = ascent.max(item.baseline);
                descent = descent.max(outer - item.baseline);
            } else {
                other = other.max(outer);
            }
        }
        line.ascent = ascent;
        line.cross = other.max(ascent + descent);
    }
    Ok(())
}

/// The sizes of the container that placing its items needs.
#[derive(Clone, Copy)]
struct Placement {
    gap_main: f32,
    /// Padding and border before the items, on each axis.
    pb_main_start: f32,
    pb_cross_start: f32,
    inner_main: f32,
    outer_main: f32,
    outer_cross: f32,
}

/// Places the items of every line: justification on the main axis (auto
/// margins first), alignment on the cross axis, and, in a layout pass, the
/// box of each item and the layout of what is inside it.
// One caller: inlined, the phase costs what it cost inside it.
#[inline(always)]
fn place_items(
    tree: &mut LayoutTree,
    setup: &FlexSetup,
    place: &Placement,
    items: &mut [Item],
    lines: &[Line],
) -> Result<(), LayoutError> {
    let FlexSetup {
        style,
        dir,
        axes,
        child_parent,
        perform,
        ..
    } = *setup;
    let Placement {
        gap_main,
        pb_main_start,
        pb_cross_start,
        inner_main,
        outer_main,
        outer_cross,
    } = *place;
    for line in lines {
        let Some(slice) = items.get_mut(line.start..line.end) else {
            continue;
        };

        // Stretch.
        for item in slice.iter_mut() {
            let align = item.align;
            if align == AlignItems::Stretch
                && axes.cross(item.bounds.size).is_none()
                && !axes.cross(item.bounds.keyword)
                && !item.auto_cross_start
                && !item.auto_cross_end
            {
                let c = line.cross - item.margin_cross_start - item.margin_cross_end;
                item.cross = clamp_cross(axes, &item.bounds, c);
            }
        }

        // Main-axis justification.
        let gaps = gap_main * slice.len().saturating_sub(1) as f32;
        let used: f32 = slice
            .iter()
            .map(|i| i.target + i.margin_main_start + i.margin_main_end)
            .sum::<f32>()
            + gaps;
        let mut free = inner_main - used;
        let auto_count = slice
            .iter()
            .map(|i| i.auto_main_start as u32 + i.auto_main_end as u32)
            .sum::<u32>();
        if free > 0.0 && auto_count > 0 {
            let share = free / auto_count as f32;
            for item in slice.iter_mut() {
                if item.auto_main_start {
                    item.margin_main_start += share;
                }
                if item.auto_main_end {
                    item.margin_main_end += share;
                }
            }
            free = 0.0;
        }
        let n = slice.len() as f32;
        // `justify-content: safe …` that would overflow packs the
        // items at the main axis's `start`.
        let safe_overflow = style.safe.justify_content && free < 0.0;
        let (leading, between) = match style.justify_content {
            _ if safe_overflow => (safe_leading(free, axes.main_start_is_start), 0.0),
            JustifyContent::Stretch | JustifyContent::FlexStart => (0.0, 0.0),
            JustifyContent::Center => (free / 2.0, 0.0),
            JustifyContent::FlexEnd => (free, 0.0),
            JustifyContent::SpaceBetween if free > 0.0 && n > 1.0 => (0.0, free / (n - 1.0)),
            JustifyContent::SpaceAround if free > 0.0 && n > 0.0 => (free / n / 2.0, free / n),
            JustifyContent::SpaceEvenly if free > 0.0 => (free / (n + 1.0), free / (n + 1.0)),
            _ => (0.0, 0.0),
        };

        let mut cursor = pb_main_start + leading;
        for item in slice.iter() {
            let main_offset = cursor + item.margin_main_start;
            cursor = main_offset + item.target + item.margin_main_end + gap_main + between;
            let main_pos = if axes.main_start_low {
                main_offset
            } else {
                outer_main - main_offset - item.target
            };

            let free_cross =
                line.cross - item.cross - item.margin_cross_start - item.margin_cross_end;
            let cross_offset = if item.auto_cross_start || item.auto_cross_end {
                let space = free_cross.max(0.0);
                match (item.auto_cross_start, item.auto_cross_end) {
                    (true, true) => item.margin_cross_start + space / 2.0,
                    (true, false) => item.margin_cross_start + space,
                    _ => item.margin_cross_start,
                }
            } else if free_cross < 0.0
                && (item.safe_align_self || style.safe.align_items)
                && matches!(item.align, AlignItems::Center | AlignItems::FlexEnd)
            {
                // A safe alignment that would overflow the line
                // aligns to the cross axis's `start`.
                item.margin_cross_start + safe_leading(free_cross, axes.cross_start_is_start)
            } else {
                match item.align {
                    AlignItems::Center => item.margin_cross_start + free_cross / 2.0,
                    AlignItems::FlexEnd => item.margin_cross_start + free_cross,
                    AlignItems::Baseline if axes.row => {
                        line.ascent - item.baseline + item.margin_cross_start
                    }
                    _ => item.margin_cross_start,
                }
            } + pb_cross_start
                + line.offset;
            let cross_pos = if axes.cross_start_low {
                cross_offset
            } else {
                outer_cross - cross_offset - item.cross
            };

            if perform {
                let size = axes.size(item.target, item.cross);
                let mut pos = axes.size(main_pos, cross_pos);
                if item.relative {
                    let item_style = tree.shared_style(item.id)?;
                    let item_dir = resolve_direction(item_style.direction, dir);
                    let (dx, dy) = relative_offset(&item_style, item_dir, child_parent);
                    pos.width += dx;
                    pos.height += dy;
                }
                tree.set_layout(
                    item.id,
                    Layout {
                        x: pos.width,
                        y: pos.height,
                        width: size.width,
                        height: size.height,
                    },
                )?;
                // A plain leaf has nothing inside to lay out: its box is
                // the one just set.
                if !item.plain_leaf {
                    compute(
                        tree,
                        item.id,
                        Size::new(Some(size.width), Some(size.height)),
                        child_parent,
                        Size::new(
                            AvailableSpace::Definite(size.width),
                            AvailableSpace::Definite(size.height),
                        ),
                        true,
                        dir,
                    )?;
                }
            }
        }
    }
    Ok(())
}

// Never inlined: its frame is large, and inlined into `compute_uncached`
// every node would pay for it, the leaves that return early included.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn flex_container(
    tree: &mut LayoutTree,
    id: NodeId,
    style: &NodeStyle,
    dir: Direction,
    bounds: &Bounds,
    children: &[NodeId],
    known: Size<Option<f32>>,
    gap_base: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    perform: bool,
) -> Result<Size<f32>, LayoutError> {
    let axes = Axes::of(style.flex_direction, style.flex_wrap, dir);
    let pb = bounds.pb;
    let (main_start_side, main_end_side) = axes.main_sides();
    let (cross_start_side, cross_end_side) = axes.cross_sides();
    let pb_main_start = pb.get(main_start_side);
    let pb_main = pb_main_start + pb.get(main_end_side);
    let pb_cross_start = pb.get(cross_start_side);
    let pb_cross = pb_cross_start + pb.get(cross_end_side);

    let known_main = axes.main(known);
    let known_cross = axes.cross(known);
    let inner = |outer: Option<f32>, pb: f32| outer.map(|v| (v - pb).max(0.0));
    let inner_avail = |known: Option<f32>, avail: AvailableSpace, pb: f32| match known {
        Some(v) => AvailableSpace::Definite((v - pb).max(0.0)),
        None => shrink_available(avail, pb),
    };
    let avail_main = inner_avail(known_main, axes.main(available), pb_main);
    // The room a column hands to its items is never wider than the column may
    // be (nor narrower than it must be), as for a measured leaf: its width
    // ends there, and text measured in the wider room had the height of
    // fewer lines than it wraps to.
    let room_cross = match axes.cross(available) {
        space if axes.row => space,
        AvailableSpace::Definite(room) => AvailableSpace::Definite(bounds.clamp_width(room)),
        AvailableSpace::MaxContent => bounds.max.width.map_or(AvailableSpace::MaxContent, |max| {
            AvailableSpace::Definite(bounds.clamp_width(max))
        }),
        AvailableSpace::MinContent => AvailableSpace::MinContent,
    };
    let avail_cross = inner_avail(known_cross, room_cross, pb_cross);
    // Percentages of children resolve against this container's inner size
    // only once it is definite; while it is being sized they count as
    // `auto` (CSS cyclic percentages). The perform pass gets the final size.
    let definite_main = inner(known_main, pb_main);
    let definite_cross = inner(known_cross, pb_cross);
    let child_parent = axes.size(definite_main, definite_cross);
    let gap_main = if axes.row {
        style.gap.column
    } else {
        style.gap.row
    }
    .resolve(inner(axes.main(gap_base), pb_main).unwrap_or(f32::NAN))
    .unwrap_or(0.0)
    .max(0.0);

    let single_line = style.flex_wrap == FlexWrap::NoWrap;

    // Flex items (in-flow children).
    let mut items = tree.buffers().items.pop().unwrap_or_default();
    items.clear();
    // Exactly what this container needs: the tree keeps one of these per
    // nesting level, and `reserve` would round a small one up to four items
    // (880 bytes a level in a deep tree).
    items.reserve_exact(children.len());
    let setup = FlexSetup {
        id,
        style,
        dir,
        axes,
        main_start_side,
        main_end_side,
        cross_start_side,
        cross_end_side,
        pb_cross,
        known_cross,
        avail_main,
        avail_cross,
        definite_main,
        child_parent,
        single_line,
        perform,
    };
    for &child in children {
        flex_item(tree, child, &setup, &mut items)?;
    }

    let gap_cross = if axes.row {
        style.gap.row
    } else {
        style.gap.column
    }
    .resolve(inner(axes.cross(gap_base), pb_cross).unwrap_or(f32::NAN))
    .unwrap_or(0.0)
    .max(0.0);
    let outer_hypothetical = |i: &Item| i.hypothetical + i.margin_main_start + i.margin_main_end;
    let total_one_line: f32 = items.iter().map(outer_hypothetical).sum::<f32>()
        + gap_main * items.len().saturating_sub(1) as f32;
    let (min_main_c, max_main_c) = (axes.main(bounds.min), axes.main(bounds.max));

    // Where lines break (CSS Flexbox §9.3): the inner main size when known;
    // otherwise, in a row, the available width; and the maximum main size.
    let break_at = if single_line {
        None
    } else {
        match inner(known_main, pb_main) {
            Some(v) => Some(v),
            None => {
                // At min-content size every item goes on its own line, so
                // the size is the largest item (CSS Flexbox §9.9.1).
                let from_available = match (axes.row, avail_main) {
                    (true, AvailableSpace::Definite(v)) => Some(v),
                    (true, AvailableSpace::MinContent) => Some(0.0),
                    _ => None,
                };
                let from_max = max_main_c.map(|m| (m - pb_main).max(0.0));
                match (from_available, from_max) {
                    (Some(a), Some(m)) => Some(a.min(m)),
                    (a, m) => a.or(m),
                }
            }
        }
    };
    let mut lines = tree.buffers().lines.pop().unwrap_or_default();
    lines.clear();
    if single_line {
        lines.reserve_exact(1);
    }
    let mut start = 0usize;
    let mut used = 0.0_f32;
    for (index, item) in items.iter().enumerate() {
        let size = outer_hypothetical(item);
        let add = if index > start { gap_main + size } else { size };
        if let Some(limit) = break_at {
            if index > start && used + add > limit + 0.001 {
                lines.push(Line::new(start, index));
                start = index;
                used = size;
                continue;
            }
        }
        used += add;
    }
    if start < items.len() || lines.is_empty() {
        lines.push(Line::new(start, items.len()));
    }
    let line_main = |items: &[Item], line: &Line| -> f32 {
        let slice = items.get(line.start..line.end).unwrap_or_default();
        slice.iter().map(outer_hypothetical).sum::<f32>()
            + gap_main * slice.len().saturating_sub(1) as f32
    };

    // The container's inner main size.
    let inner_main = match inner(known_main, pb_main) {
        Some(v) => v,
        None => {
            let content = if axes.row {
                // Shrink-to-fit applies to the inline axis only; block
                // sizes are content sizes.
                match avail_main {
                    AvailableSpace::Definite(a) => total_one_line.min(a),
                    AvailableSpace::MinContent if !single_line => lines
                        .iter()
                        .map(|l| line_main(&items, l))
                        .fold(0.0_f32, f32::max),
                    _ => total_one_line,
                }
            } else {
                lines
                    .iter()
                    .map(|l| line_main(&items, l))
                    .fold(0.0_f32, f32::max)
            };
            (clamp(content + pb_main, min_main_c, max_main_c) - pb_main).max(0.0)
        }
    };

    for line in &lines {
        if let Some(slice) = items.get_mut(line.start..line.end) {
            let gaps = gap_main * slice.len().saturating_sub(1) as f32;
            resolve_flexible_lengths(tree, slice, inner_main, gaps, axes, child_parent, dir)?;
        }
    }

    // Cross sizes.
    for item in items.iter_mut() {
        item.cross = match axes.cross(item.bounds.size) {
            Some(c) => clamp_cross(axes, &item.bounds, c),
            // An item stretched across a known line (`measure_cross`
            // holds the stretch only then: one line, a known cross size)
            // gets the line's size when it is placed; measuring its content
            // first only to throw the answer away cost a pass over its
            // whole subtree.
            None if item.measure_cross.is_some() => {
                clamp_cross(axes, &item.bounds, item.measure_cross.unwrap_or(0.0))
            }
            None => {
                let cross_avail =
                    shrink_available(avail_cross, item.margin_cross_start + item.margin_cross_end);
                let measured = compute(
                    tree,
                    item.id,
                    axes.size(Some(item.target), None),
                    child_parent,
                    axes.size(AvailableSpace::Definite(item.target), cross_avail),
                    false,
                    dir,
                )?;
                axes.cross(measured)
            }
        };
    }

    // Line cross sizes, then the container's cross size. In a row,
    // baseline-aligned items share the line's largest ascent and descent.
    line_cross_sizes(tree, &setup, &mut items, &mut lines)?;
    let lines_cross: f32 = lines.iter().map(|l| l.cross).sum::<f32>()
        + gap_cross * lines.len().saturating_sub(1) as f32;
    let (min_cross_c, max_cross_c) = (axes.cross(bounds.min), axes.cross(bounds.max));
    let outer_cross = match known_cross {
        Some(c) => c,
        None => clamp(lines_cross + pb_cross, min_cross_c, max_cross_c).max(pb_cross),
    };
    let inner_cross = (outer_cross - pb_cross).max(0.0);
    let outer_main = known_main.unwrap_or((inner_main + pb_main).max(pb_main));

    // align-content (multi-line containers); a single-line container's line
    // takes the container's inner cross size.
    if single_line {
        if let Some(line) = lines.first_mut() {
            line.cross = inner_cross;
        }
    } else {
        let free = inner_cross - lines_cross;
        let n = lines.len() as f32;
        // `align-content: safe …` that would overflow packs the
        // lines at the cross axis's `start`.
        let safe_overflow = style.safe.align_content && free < 0.0;
        let (leading, between) = match style.align_content {
            _ if safe_overflow => (safe_leading(free, axes.cross_start_is_start), 0.0),
            AlignContent::FlexStart => (0.0, 0.0),
            AlignContent::FlexEnd => (free, 0.0),
            AlignContent::Center => (free / 2.0, 0.0),
            AlignContent::Stretch => {
                if free > 0.0 {
                    for line in lines.iter_mut() {
                        line.cross += free / n;
                    }
                }
                (0.0, 0.0)
            }
            AlignContent::SpaceBetween if free > 0.0 && n > 1.0 => (0.0, free / (n - 1.0)),
            AlignContent::SpaceBetween => (0.0, 0.0),
            AlignContent::SpaceAround if free > 0.0 => (free / n / 2.0, free / n),
            AlignContent::SpaceEvenly if free > 0.0 => (free / (n + 1.0), free / (n + 1.0)),
            // With no room left, Chrome packs the lines at the start.
            AlignContent::SpaceAround | AlignContent::SpaceEvenly => (0.0, 0.0),
        };
        let mut offset = leading;
        for line in lines.iter_mut() {
            line.offset = offset;
            offset += line.cross + gap_cross + between;
        }
    }

    if perform {
        let first = lines.first().map_or(0, |l| l.end - l.start);
        tree.set_first_line(id, first)?;
    }
    let place = Placement {
        gap_main,
        pb_main_start,
        pb_cross_start,
        inner_main,
        outer_main,
        outer_cross,
    };
    place_items(tree, &setup, &place, &mut items, &lines)?;

    // A positioned container (not static) is the containing block of its
    // absolute descendants reached through static nodes (CSS 2 §10.1).
    if perform && style.position_type != PositionType::Static {
        let size = axes.size(outer_main, outer_cross);
        let border = resolve_border(&style.rare.border, dir);
        layout_absolute_descendants(tree, id, size, border, id, (0.0, 0.0), dir)?;
    }

    let buffers = tree.buffers();
    buffers.items.push(items);
    buffers.lines.push(lines);
    Ok(axes.size(outer_main, outer_cross))
}

/// A node's first baseline from the top of its border box (Yoga's rule):
/// its own baseline function, else the baseline of its reference-baseline
/// child, or of its first baseline-aligned child, or of its first child;
/// with no child, its bottom edge.
pub(crate) fn first_baseline(tree: &mut LayoutTree, id: NodeId) -> Result<f32, LayoutError> {
    let layout = tree.unrounded(id)?;
    if let Some(baseline) = tree.call_baseline(id, layout.width, layout.height)? {
        return Ok(baseline);
    }
    let style = tree.shared_style(id)?;
    let mut children = Vec::new();
    tree.flow_children(id, &mut children)?;
    let first_line = tree.first_line(id)?;
    let mut chosen = None;
    let mut in_flow = 0usize;
    for child in children {
        let child_style = tree.shared_style(child)?;
        if child_style.display == Display::None
            || child_style.position_type == PositionType::Absolute
        {
            continue;
        }
        if in_flow >= first_line {
            break;
        }
        in_flow += 1;
        // An item with auto block margins does not take part in
        // baseline alignment (CSS Box Alignment §9.1), so it does not
        // choose the container's baseline either.
        let auto_block_margins = child_style
            .rare
            .margin
            .resolve(PhysicalEdge::Top, Direction::Ltr)
            .is_auto()
            || child_style
                .rare
                .margin
                .resolve(PhysicalEdge::Bottom, Direction::Ltr)
                .is_auto();
        if child_style.reference_baseline
            || (align_of(&child_style, style.align_items) == AlignItems::Baseline
                && !auto_block_margins)
        {
            chosen = Some(child);
            break;
        }
        if chosen.is_none() {
            chosen = Some(child);
        }
    }
    match chosen {
        Some(child) => {
            let child_style = tree.shared_style(child)?;
            let child_layout = tree.unrounded(child)?;
            // A relative offset moves the box, not the baseline it
            // hands to its parent (CSS 2 §9.4.3).
            let offset = if child_style.position_type == PositionType::Relative {
                let dir = resolve_direction(child_style.direction, Direction::Ltr);
                relative_offset(
                    &child_style,
                    dir,
                    Size::new(Some(layout.width), Some(layout.height)),
                )
                .1
            } else {
                0.0
            };
            Ok(child_layout.y - offset + first_baseline(tree, child)?)
        }
        None => Ok(layout.height),
    }
}

/// Offset of a relatively positioned node: `left` (else minus `right`) and
/// `top` (else minus `bottom`), percentages of the containing block.
pub(crate) fn relative_offset(
    style: &NodeStyle,
    dir: Direction,
    base: Size<Option<f32>>,
) -> (f32, f32) {
    let get = |side, base: Option<f32>| {
        style
            .rare
            .inset
            .resolve(side, dir)
            .resolve(base.unwrap_or(f32::NAN))
    };
    let dx = match (
        get(PhysicalEdge::Left, base.width),
        get(PhysicalEdge::Right, base.width),
    ) {
        // Both set: the start side wins (CSS 2 §9.4.3), the right one in RTL.
        (Some(_), Some(right)) if dir == Direction::Rtl => -right,
        (Some(left), _) => left,
        (None, Some(right)) => -right,
        _ => 0.0,
    };
    let dy = match (
        get(PhysicalEdge::Top, base.height),
        get(PhysicalEdge::Bottom, base.height),
    ) {
        (Some(top), _) => top,
        (None, Some(bottom)) => -bottom,
        _ => 0.0,
    };
    (dx, dy)
}

/// Lays out the absolute descendants of the containing block `cb` found
/// under `node`: its absolute children, and those of static descendants
/// (positioned nodes are the containing blocks of their own).
/// `offset` is `node`'s border-box origin relative to `cb`'s.
pub(crate) fn layout_absolute_descendants(
    tree: &mut LayoutTree,
    cb: NodeId,
    cb_size: Size<f32>,
    cb_border: Sides,
    node: NodeId,
    offset: (f32, f32),
    dir: Direction,
) -> Result<(), LayoutError> {
    let node_size = if node == cb {
        cb_size
    } else {
        let layout = tree.unrounded(node)?;
        Size::new(layout.width, layout.height)
    };
    let node_dir = resolve_direction(tree.stored_style(node)?.direction, dir);
    // Through `display: contents`: those nodes have no box, whatever their
    // own position says, and their children are this node's.
    let mut children = Vec::new();
    tree.flow_children(node, &mut children)?;
    for child in children {
        let child_style = tree.shared_style(child)?;
        if child_style.display == Display::None {
            continue;
        }
        match child_style.position_type {
            PositionType::Absolute => layout_absolute(
                tree,
                child,
                AbsoluteParent {
                    id: node,
                    size: node_size,
                    offset,
                    dir: node_dir,
                },
                cb_size,
                cb_border,
            )?,
            PositionType::Static => {
                let layout = tree.unrounded(child)?;
                layout_absolute_descendants(
                    tree,
                    cb,
                    cb_size,
                    cb_border,
                    child,
                    (offset.0 + layout.x, offset.1 + layout.y),
                    node_dir,
                )?;
            }
            PositionType::Relative => {}
        }
    }
    Ok(())
}

/// The in-flow parent of an absolute node, for its static position.
#[derive(Debug, Clone, Copy)]
struct AbsoluteParent {
    id: NodeId,
    size: Size<f32>,
    /// Border-box origin relative to the containing block's.
    offset: (f32, f32),
    dir: Direction,
}

/// Sizes and places one absolutely positioned node against its containing
/// block's padding box. Without insets on an axis, it keeps its static
/// position: where its parent would put it as its only flex item.
fn layout_absolute(
    tree: &mut LayoutTree,
    child: NodeId,
    parent: AbsoluteParent,
    cb_size: Size<f32>,
    cb_border: Sides,
) -> Result<(), LayoutError> {
    let style = tree.shared_style(child)?;
    let dir = resolve_direction(style.direction, parent.dir);
    let pw = (cb_size.width - cb_border.horizontal()).max(0.0);
    let ph = (cb_size.height - cb_border.vertical()).max(0.0);
    let base = Size::new(Some(pw), Some(ph));
    let bounds = Bounds::of(&style, dir, base);
    let inset = |side, base: f32| style.rare.inset.resolve(side, dir).resolve(base);
    let left = inset(PhysicalEdge::Left, pw);
    let right = inset(PhysicalEdge::Right, pw);
    let top = inset(PhysicalEdge::Top, ph);
    let bottom = inset(PhysicalEdge::Bottom, ph);
    let margin = resolve_margins(&style, dir, Some(pw)).sides;

    let mut width = bounds.size.width;
    if width.is_none() && !bounds.keyword.width {
        if let (Some(l), Some(r)) = (left, right) {
            width = Some(pw - l - r - margin.horizontal());
        }
    }
    let mut height = bounds.size.height;
    if height.is_none() && !bounds.keyword.height {
        if let (Some(t), Some(b)) = (top, bottom) {
            height = Some(ph - t - b - margin.vertical());
        }
    }
    let width = width.map(|w| bounds.clamp_width(w));
    let height = height.map(|h| bounds.clamp_height(h));
    // Shrink-to-fit: the room between the insets that are set.
    let available = Size::new(
        AvailableSpace::Definite(
            (pw - left.unwrap_or(0.0) - right.unwrap_or(0.0) - margin.horizontal()).max(0.0),
        ),
        AvailableSpace::Definite(
            (ph - top.unwrap_or(0.0) - bottom.unwrap_or(0.0) - margin.vertical()).max(0.0),
        ),
    );
    let size = compute(
        tree,
        child,
        Size::new(width, height),
        base,
        available,
        false,
        dir,
    )?;
    compute(
        tree,
        child,
        Size::new(Some(size.width), Some(size.height)),
        base,
        Size::new(
            AvailableSpace::Definite(size.width),
            AvailableSpace::Definite(size.height),
        ),
        true,
        dir,
    )?;

    let parent_style = tree.shared_style(parent.id)?;
    let (static_x, static_y) = static_position(&parent_style, parent, &style, size, margin, base)?;
    let rtl = matches!(dir, Direction::Rtl);
    let from_left = |l: f32| cb_border.left + l + margin.left;
    let from_right = |r: f32| cb_size.width - cb_border.right - r - margin.right - size.width;
    let x = match (left, right) {
        (Some(_), Some(r)) if rtl => from_right(r),
        (Some(l), _) => from_left(l),
        (None, Some(r)) => from_right(r),
        (None, None) => parent.offset.0 + static_x,
    };
    let y = match (top, bottom) {
        (Some(t), _) => cb_border.top + t + margin.top,
        (None, Some(b)) => cb_size.height - cb_border.bottom - b - margin.bottom - size.height,
        (None, None) => parent.offset.1 + static_y,
    };
    tree.set_layout(
        child,
        Layout {
            x: x - parent.offset.0,
            y: y - parent.offset.1,
            width: size.width,
            height: size.height,
        },
    )
}

/// Where a flex container places an absolute child as if it were its only
/// item (CSS Flexbox §4.1), relative to the container's border box.
fn static_position(
    parent_style: &NodeStyle,
    parent: AbsoluteParent,
    style: &NodeStyle,
    size: Size<f32>,
    margin: Sides,
    base: Size<Option<f32>>,
) -> Result<(f32, f32), LayoutError> {
    let pb = padding_border(parent_style, parent.dir, base.width);
    if parent_style.display == Display::Grid {
        // A grid places it as the only item of an area that is its content
        // box, aligned by `justify-self` and `align-self` (CSS Grid §9.1).
        let rtl = parent.dir == Direction::Rtl;
        let item_dir = resolve_direction(style.direction, parent.dir);
        let justify = align_in_direction(
            style.justify_self,
            parent_style.justify_items,
            item_dir == parent.dir,
        );
        let free_x = parent.size.width - pb.left - pb.right - size.width - margin.horizontal();
        let start = match justify {
            AlignItems::Center => free_x / 2.0,
            AlignItems::FlexEnd => free_x,
            _ => 0.0,
        };
        let x = if rtl {
            parent.size.width - pb.right - margin.right - start - size.width
        } else {
            pb.left + margin.left + start
        };
        let free_y = parent.size.height - pb.top - pb.bottom - size.height - margin.vertical();
        let y = pb.top
            + margin.top
            + match align_of(style, parent_style.align_items) {
                AlignItems::Center => free_y / 2.0,
                AlignItems::FlexEnd => free_y,
                _ => 0.0,
            };
        return Ok((x, y));
    }
    let axes = Axes::of(
        parent_style.flex_direction,
        parent_style.flex_wrap,
        parent.dir,
    );
    let (main_start, main_end) = axes.main_sides();
    let (cross_start, cross_end) = axes.cross_sides();
    let inner_main = axes.main(parent.size) - pb.get(main_start) - pb.get(main_end);
    let inner_cross = axes.cross(parent.size) - pb.get(cross_start) - pb.get(cross_end);
    let outer_main = axes.main(size) + margin.get(main_start) + margin.get(main_end);
    let outer_cross = axes.cross(size) + margin.get(cross_start) + margin.get(cross_end);
    let free_main = inner_main - outer_main;
    let main_offset = pb.get(main_start)
        + margin.get(main_start)
        + match parent_style.justify_content {
            JustifyContent::Center | JustifyContent::SpaceAround | JustifyContent::SpaceEvenly => {
                free_main / 2.0
            }
            JustifyContent::FlexEnd => free_main,
            _ => 0.0,
        };
    let free_cross = inner_cross - outer_cross;
    let cross_offset = pb.get(cross_start)
        + margin.get(cross_start)
        + match align_of(style, parent_style.align_items) {
            AlignItems::Center => free_cross / 2.0,
            AlignItems::FlexEnd => free_cross,
            _ => 0.0,
        };
    let main_pos = if axes.main_start_low {
        main_offset
    } else {
        axes.main(parent.size) - main_offset - axes.main(size)
    };
    let cross_pos = if axes.cross_start_low {
        cross_offset
    } else {
        axes.cross(parent.size) - cross_offset - axes.cross(size)
    };
    let pos = axes.size(main_pos, cross_pos);
    Ok((pos.width, pos.height))
}

fn clamp_cross(axes: Axes, bounds: &Bounds, c: f32) -> f32 {
    if axes.row {
        bounds.clamp_height(c)
    } else {
        bounds.clamp_width(c)
    }
}

/// The alignment of an item on an axis where its own direction is the
/// container's (`self-start` is `flex-start` there).
pub(crate) fn align_of(style: &NodeStyle, parent: AlignItems) -> AlignItems {
    align_in_direction(style.align_self, parent, true)
}

/// `align` over `parent`, with `self-start`/`self-end` resolved: on the
/// container's sides when `same_direction`, else swapped.
pub(crate) fn align_in_direction(
    align: AlignSelf,
    parent: AlignItems,
    same_direction: bool,
) -> AlignItems {
    let value = match align {
        AlignSelf::Auto => parent,
        AlignSelf::FlexStart => AlignItems::FlexStart,
        AlignSelf::Center => AlignItems::Center,
        AlignSelf::FlexEnd => AlignItems::FlexEnd,
        AlignSelf::Stretch => AlignItems::Stretch,
        AlignSelf::Baseline => AlignItems::Baseline,
        AlignSelf::SelfStart => AlignItems::SelfStart,
        AlignSelf::SelfEnd => AlignItems::SelfEnd,
    };
    match (value, same_direction) {
        (AlignItems::SelfStart, true) | (AlignItems::SelfEnd, false) => AlignItems::FlexStart,
        (AlignItems::SelfEnd, true) | (AlignItems::SelfStart, false) => AlignItems::FlexEnd,
        (other, _) => other,
    }
}

/// The automatic minimum main size (CSS Flexbox §4.5): the smaller of the
/// specified size and the min-content size, for items that are not scroll
/// containers.
fn automatic_minimum(
    tree: &mut LayoutTree,
    item: &Item,
    axes: Axes,
    parent: Size<Option<f32>>,
    dir: Direction,
) -> Result<f32, LayoutError> {
    let pb = axes.main(Size::new(
        item.bounds.pb.horizontal(),
        item.bounds.pb.vertical(),
    ));
    if item.clips {
        return Ok(pb);
    }
    // Measured at the item's cross size when that size can change the
    // main one (a height follows the width; an aspect ratio links both).
    let cross_matters = !axes.row || item.has_aspect_ratio;
    let (known_cross, cross_avail) = if cross_matters {
        (item.measure_cross, item.cross_avail)
    } else {
        (None, AvailableSpace::MaxContent)
    };
    let min_content = axes.main(compute_with(
        tree,
        item.id,
        axes.size(None, known_cross),
        parent,
        axes.size(AvailableSpace::MinContent, cross_avail),
        false,
        dir,
        axes.size(true, false),
    )?);
    let mut value = match axes.main(item.bounds.size) {
        Some(specified) => specified.min(min_content),
        None => min_content,
    };
    if let Some(max) = axes.main(item.bounds.max) {
        value = value.min(max);
    }
    Ok(value.max(pb))
}

/// CSS Flexbox §9.7: resolves the flexible lengths of one line.
fn resolve_flexible_lengths(
    tree: &mut LayoutTree,
    items: &mut [Item],
    inner_main: f32,
    gaps: f32,
    axes: Axes,
    parent: Size<Option<f32>>,
    dir: Direction,
) -> Result<(), LayoutError> {
    let outer_hypothetical: f32 = items
        .iter()
        .map(|i| i.hypothetical + i.margin_main_start + i.margin_main_end)
        .sum::<f32>()
        + gaps;
    let growing = outer_hypothetical < inner_main;
    for item in items.iter_mut() {
        item.target = item.hypothetical;
        let factor = if growing {
            item.flex_grow
        } else {
            item.flex_shrink
        };
        item.frozen = factor <= 0.0
            || (growing && item.basis > item.hypothetical)
            || (!growing && item.basis < item.hypothetical);
    }
    let margins = |i: &Item| i.margin_main_start + i.margin_main_end;
    let initial_free = inner_main
        - gaps
        - items
            .iter()
            .map(|i| margins(i) + if i.frozen { i.target } else { i.basis })
            .sum::<f32>();

    // Each round freezes at least one item, so this ends.
    for _ in 0..=items.len() {
        if items.iter().all(|i| i.frozen) {
            break;
        }
        let mut remaining = inner_main
            - gaps
            - items
                .iter()
                .map(|i| margins(i) + if i.frozen { i.target } else { i.basis })
                .sum::<f32>();
        let sum_factors: f32 = items
            .iter()
            .filter(|i| !i.frozen)
            .map(|i| if growing { i.flex_grow } else { i.flex_shrink })
            .sum();
        if sum_factors < 1.0 {
            let scaled = initial_free * sum_factors;
            if scaled.abs() < remaining.abs() {
                remaining = scaled;
            }
        }
        let pb_main =
            |i: &Item| axes.main(Size::new(i.bounds.pb.horizontal(), i.bounds.pb.vertical()));
        if growing {
            for item in items.iter_mut().filter(|i| !i.frozen) {
                item.target = if sum_factors > 0.0 {
                    item.basis + remaining * item.flex_grow / sum_factors
                } else {
                    item.basis
                };
            }
        } else {
            let sum_scaled: f32 = items
                .iter()
                .filter(|i| !i.frozen)
                .map(|i| i.flex_shrink * (i.basis - pb_main(i)).max(0.0))
                .sum();
            for item in items.iter_mut().filter(|i| !i.frozen) {
                let scaled = item.flex_shrink * (item.basis - pb_main(item)).max(0.0);
                item.target = if sum_scaled > 0.0 {
                    item.basis - remaining.abs() * scaled / sum_scaled
                } else {
                    item.basis
                };
            }
        }

        // Clamp and freeze.
        let mut total_violation = 0.0;
        let mut violations: Vec<f32> = vec![0.0; items.len()];
        for (index, item) in items.iter_mut().enumerate() {
            if item.frozen {
                continue;
            }
            let min = match axes.main(item.bounds.min) {
                Some(min) => Some(min),
                // An item that did not shrink below a base size taken from
                // its own size or content already holds its automatic
                // minimum (which is at most that size): nothing to measure.
                None if !growing && !item.basis_from_flex_basis && item.target >= item.basis => {
                    None
                }
                None if !growing => {
                    if item.auto_min.is_none() {
                        item.auto_min = Some(automatic_minimum(tree, item, axes, parent, dir)?);
                    }
                    item.auto_min
                }
                None => None,
            };
            let clamped = clamp(item.target, min, axes.main(item.bounds.max)).max(pb_main(item));
            let violation = clamped - item.target;
            item.target = clamped;
            total_violation += violation;
            if let Some(v) = violations.get_mut(index) {
                *v = violation;
            }
        }
        for (item, violation) in items.iter_mut().zip(violations) {
            if item.frozen {
                continue;
            }
            if total_violation == 0.0
                || (total_violation > 0.0 && violation > 0.0)
                || (total_violation < 0.0 && violation < 0.0)
            {
                item.frozen = true;
            }
        }
    }
    Ok(())
}

/// Rounds every box to the pixel grid like Yoga: positions relative to the
/// parent, sizes from the rounded absolute edges, so neighbours never leave
/// a gap or overlap. Answers whether the box is another one, or one below it.
fn round_to_pixel_grid(
    tree: &mut LayoutTree,
    id: NodeId,
    parent_x: f32,
    parent_y: f32,
    scale: f32,
) -> Result<bool, LayoutError> {
    // Nothing changed below this node and it did not move: its rounding
    // stands (incremental layouts round only what changed).
    if tree.rounding_current(id, (parent_x, parent_y), scale)? {
        return Ok(false);
    }
    let layout = tree.unrounded(id)?;
    let abs_x = parent_x + layout.x;
    let abs_y = parent_y + layout.y;
    let rounded = if scale > 0.0 {
        Layout {
            x: round_value(layout.x, scale),
            y: round_value(layout.y, scale),
            width: round_value(abs_x + layout.width, scale) - round_value(abs_x, scale),
            height: round_value(abs_y + layout.height, scale) - round_value(abs_y, scale),
        }
    } else {
        layout
    };
    let before = tree.layout(id)?;
    let mut changed = (before.width, before.height) != (rounded.width, rounded.height);
    tree.set_rounded(id, rounded)?;
    let count = tree.children(id)?.len();
    for i in 0..count {
        if let Some(child) = tree.children(id)?.get(i).copied() {
            changed |= round_to_pixel_grid(tree, child, abs_x, abs_y, scale)?;
        }
    }
    tree.rounding_done(id, (parent_x, parent_y), changed)?;
    Ok(changed || (before.x, before.y) != (rounded.x, rounded.y))
}

fn round_value(value: f32, scale: f32) -> f32 {
    let scaled = f64::from(value) * f64::from(scale);
    let mut fraction = scaled % 1.0;
    if fraction < 0.0 {
        fraction += 1.0;
    }
    let near = |a: f64, b: f64| (a - b).abs() < 0.0001;
    let rounded = if near(fraction, 0.0) {
        scaled - fraction
    } else if near(fraction, 1.0) || fraction > 0.5 || near(fraction, 0.5) {
        scaled - fraction + 1.0
    } else {
        scaled - fraction
    };
    (rounded / f64::from(scale)) as f32
}

/// Whether a style resolves anything against its containing block's size.
pub(crate) fn uses_percentages(style: &NodeStyle) -> bool {
    let percent = |len: Length| matches!(len, Length::Percent(_));
    let edges = |edges: &Edges<Length>| {
        [
            PhysicalEdge::Left,
            PhysicalEdge::Top,
            PhysicalEdge::Right,
            PhysicalEdge::Bottom,
        ]
        .into_iter()
        .any(|side| {
            percent(edges.resolve(side, Direction::Ltr))
                || percent(edges.resolve(side, Direction::Rtl))
        })
    };
    percent(style.size.width)
        || percent(style.size.height)
        || percent(style.min_size.width)
        || percent(style.min_size.height)
        || percent(style.max_size.width)
        || percent(style.max_size.height)
        || percent(style.flex_basis)
        || edges(&style.rare.margin)
        || edges(&style.rare.padding)
        || edges(&style.rare.inset)
}
