//! How a tree keeps the style of a node: in two halves, each shared
//! with every other node that has an equal one.
//!
//! [`Style`] is what callers write and read: 464 bytes, of which 352 are
//! the four sets of edges and the grid placement. Screens repeat those far
//! more than they repeat whole styles (in the gallery, one distinct set per
//! twelve nodes against one distinct style per three), so they are kept
//! apart: a node whose size is its own still shares its margins, padding,
//! border, insets and grid placement with the rest.

use std::ops::Deref;
use std::rc::Rc;

use crate::edges::Edges;
use crate::length::{Gap, Length, Size, SizeKeywords};
use crate::style::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, Display, FlexDirection, FlexWrap,
    JustifyContent, Overflow, PositionType, SafeAlignment, Style,
};
use crate::GridPlacement;

/// The half of a [`Style`] that differs most between nodes: everything but
/// the edges and the grid placement. The fields are those of [`Style`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StyleCore {
    // The fields that most often tell two styles apart come first: a
    // comparison of two different styles ends at the first one that differs.
    pub size: Size<Length>,
    pub flex_grow: f32,
    pub flex_direction: FlexDirection,
    pub gap: Gap,
    pub display: Display,
    pub position_type: PositionType,
    pub direction: Direction,
    pub flex_wrap: FlexWrap,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub align_self: AlignSelf,
    pub align_content: AlignContent,
    pub flex_shrink: f32,
    pub flex_basis: Length,
    pub min_size: Size<Length>,
    pub max_size: Size<Length>,
    pub size_keywords: SizeKeywords,
    pub aspect_ratio: Option<f32>,
    pub box_sizing: BoxSizing,
    pub overflow: Overflow,
    pub reference_baseline: bool,
    pub justify_items: AlignItems,
    pub safe: SafeAlignment,
    pub justify_self: AlignSelf,
}

/// The half of a [`Style`] that nodes share most: the edges and the grid
/// placement. The fields are those of [`Style`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StyleRare {
    pub padding: Edges<Length>,
    pub margin: Edges<Length>,
    pub border: Edges<Option<f32>>,
    pub inset: Edges<Length>,
    pub grid_row: GridPlacement,
    pub grid_column: GridPlacement,
}

impl Style {
    /// The two halves a tree stores.
    pub(crate) fn split(&self) -> (StyleCore, StyleRare) {
        (
            StyleCore {
                display: self.display,
                position_type: self.position_type,
                direction: self.direction,
                flex_direction: self.flex_direction,
                flex_wrap: self.flex_wrap,
                justify_content: self.justify_content,
                align_items: self.align_items,
                align_self: self.align_self,
                align_content: self.align_content,
                flex_grow: self.flex_grow,
                flex_shrink: self.flex_shrink,
                flex_basis: self.flex_basis,
                size: self.size,
                min_size: self.min_size,
                max_size: self.max_size,
                size_keywords: self.size_keywords,
                aspect_ratio: self.aspect_ratio,
                gap: self.gap,
                box_sizing: self.box_sizing,
                overflow: self.overflow,
                reference_baseline: self.reference_baseline,
                justify_items: self.justify_items,
                safe: self.safe,
                justify_self: self.justify_self,
            },
            StyleRare {
                margin: self.margin,
                padding: self.padding,
                border: self.border,
                inset: self.inset,
                grid_row: self.grid_row,
                grid_column: self.grid_column,
            },
        )
    }
}

/// The style of a node as the tree keeps it and the layout reads it. The
/// common half is read through it directly (`style.size`); the other as
/// `style.rare.padding`.
#[derive(Debug, Clone)]
pub(crate) struct NodeStyle {
    core: Rc<StyleCore>,
    pub rare: Rc<StyleRare>,
}

impl Deref for NodeStyle {
    type Target = StyleCore;

    fn deref(&self) -> &StyleCore {
        &self.core
    }
}

impl NodeStyle {
    /// The whole style, as callers gave it.
    pub fn whole(&self) -> Style {
        let (core, rare) = (&*self.core, &*self.rare);
        Style {
            display: core.display,
            position_type: core.position_type,
            direction: core.direction,
            flex_direction: core.flex_direction,
            flex_wrap: core.flex_wrap,
            justify_content: core.justify_content,
            align_items: core.align_items,
            align_self: core.align_self,
            align_content: core.align_content,
            flex_grow: core.flex_grow,
            flex_shrink: core.flex_shrink,
            flex_basis: core.flex_basis,
            size: core.size,
            min_size: core.min_size,
            max_size: core.max_size,
            size_keywords: core.size_keywords,
            aspect_ratio: core.aspect_ratio,
            margin: rare.margin,
            padding: rare.padding,
            border: rare.border,
            inset: rare.inset,
            gap: core.gap,
            box_sizing: core.box_sizing,
            overflow: core.overflow,
            reference_baseline: core.reference_baseline,
            grid_row: rare.grid_row,
            grid_column: rare.grid_column,
            justify_items: core.justify_items,
            safe: core.safe,
            justify_self: core.justify_self,
        }
    }

    /// Whether this is `style`, field by field: no copy of either is made
    /// (a host asks this of every node on every pass). Naming every field
    /// keeps a new one from being left out.
    pub fn equals(&self, style: &Style) -> bool {
        let Style {
            display,
            position_type,
            direction,
            flex_direction,
            flex_wrap,
            justify_content,
            align_items,
            align_self,
            align_content,
            flex_grow,
            flex_shrink,
            flex_basis,
            size,
            min_size,
            max_size,
            size_keywords,
            aspect_ratio,
            margin,
            padding,
            border,
            inset,
            gap,
            box_sizing,
            overflow,
            reference_baseline,
            grid_row,
            grid_column,
            justify_items,
            safe,
            justify_self,
        } = style;
        let (core, rare) = (&*self.core, &*self.rare);
        core.size == *size
            && core.flex_grow == *flex_grow
            && core.flex_direction == *flex_direction
            && core.gap == *gap
            && core.display == *display
            && core.position_type == *position_type
            && core.direction == *direction
            && core.flex_wrap == *flex_wrap
            && core.justify_content == *justify_content
            && core.align_items == *align_items
            && core.align_self == *align_self
            && core.align_content == *align_content
            && core.flex_shrink == *flex_shrink
            && core.flex_basis == *flex_basis
            && core.min_size == *min_size
            && core.max_size == *max_size
            && core.size_keywords == *size_keywords
            && core.aspect_ratio == *aspect_ratio
            && core.box_sizing == *box_sizing
            && core.overflow == *overflow
            && core.reference_baseline == *reference_baseline
            && core.justify_items == *justify_items
            && core.safe == *safe
            && core.justify_self == *justify_self
            && rare.padding == *padding
            && rare.margin == *margin
            && rare.border == *border
            && rare.inset == *inset
            && rare.grid_row == *grid_row
            && rare.grid_column == *grid_column
    }

    /// Whether this is `style`, half by half.
    #[cfg(test)]
    pub fn is(&self, core: &StyleCore, rare: &StyleRare) -> bool {
        *self.core == *core && *self.rare == *rare
    }

    /// Whether both halves are the very ones of `other` (tests).
    #[cfg(test)]
    pub fn shares_with(&self, other: &Self) -> (bool, bool) {
        (
            Rc::ptr_eq(&self.core, &other.core),
            Rc::ptr_eq(&self.rare, &other.rare),
        )
    }
}

/// Mixes one more number into a hash.
fn mix(hash: u32, part: u32) -> u32 {
    (hash ^ part).wrapping_mul(0x0100_0193).rotate_left(5)
}

fn length_bits(length: Length) -> u32 {
    match length {
        Length::Undefined => 0,
        Length::Auto => 1,
        Length::Points(v) => v.to_bits().rotate_left(7) ^ 2,
        Length::Percent(v) => v.to_bits().rotate_left(13) ^ 3,
    }
}

/// Where a common half goes in its pool. Every field that tells two styles
/// apart in practice is in; the keywords and `safe` are left to the full
/// comparison that follows.
fn hash_core(core: &StyleCore) -> u32 {
    let enums = core.display as u32
        | (core.position_type as u32) << 3
        | (core.direction as u32) << 6
        | (core.flex_direction as u32) << 9
        | (core.flex_wrap as u32) << 12
        | (core.justify_content as u32) << 15
        | (core.align_items as u32) << 19
        | (core.align_self as u32) << 23
        | (core.align_content as u32) << 27;
    let more = core.box_sizing as u32
        | (core.overflow as u32) << 2
        | u32::from(core.reference_baseline) << 5
        | (core.justify_items as u32) << 6
        | (core.justify_self as u32) << 10;
    [
        enums,
        more,
        core.flex_grow.to_bits(),
        core.flex_shrink.to_bits(),
        length_bits(core.flex_basis),
        length_bits(core.size.width),
        length_bits(core.size.height),
        length_bits(core.min_size.width),
        length_bits(core.min_size.height),
        length_bits(core.max_size.width),
        length_bits(core.max_size.height),
        core.aspect_ratio.map_or(0, |ratio| ratio.to_bits() ^ 1),
        length_bits(core.gap.row),
        length_bits(core.gap.column),
    ]
    .into_iter()
    .fold(0x9e37_79b9, mix)
}

/// Where an edges half goes in its pool: every edge of the four sets. The
/// grid placement is left to the full comparison.
fn hash_rare(rare: &StyleRare) -> u32 {
    let lengths = |hash: u32, edges: &Edges<Length>| {
        edges
            .slots()
            .iter()
            .fold(hash, |hash, length| mix(hash, length_bits(*length)))
    };
    let hash = lengths(0x9e37_79b9, &rare.margin);
    let hash = lengths(hash, &rare.padding);
    let hash = lengths(hash, &rare.inset);
    rare.border.slots().iter().fold(hash, |hash, width| {
        mix(hash, width.map_or(0, |width| width.to_bits() ^ 1))
    })
}

/// Values recently given to nodes, for sharing: a small table of buckets of
/// two. It starts with a few slots and grows with the number of different
/// values it holds, so a small tree keeps a small table; past its largest
/// size the older value of a full bucket gives its place.
#[derive(Debug)]
struct Pool<T> {
    /// Two slots per bucket; the length is a power of two, or zero.
    slots: Vec<Option<Rc<T>>>,
    held: usize,
    hash: fn(&T) -> u32,
    /// The values shared last: nodes made one after another take turns
    /// among a few, and comparing with those is cheaper than hashing (two
    /// different values usually differ in their first fields).
    recent: [Option<Rc<T>>; RECENT],
    /// Which of `recent` gives its place next.
    turn: usize,
}

/// Values a pool compares with before it hashes.
const RECENT: usize = 8;

/// Slots of a pool that has just received its first value.
const FIRST_SLOTS: usize = 8;
/// A pool never grows past this many slots.
const MOST_SLOTS: usize = 1024;

impl<T: PartialEq> Pool<T> {
    fn new(hash: fn(&T) -> u32) -> Self {
        Self {
            slots: Vec::new(),
            held: 0,
            hash,
            recent: [const { None }; RECENT],
            turn: 0,
        }
    }

    /// The first slot of the bucket of `hash`.
    fn bucket(&self, hash: u32) -> usize {
        let buckets = self.slots.len() / 2;
        // The fields that differ may have left only a few bits of the hash
        // different: spread them before the mask takes the low ones (the
        // table length is a power of two).
        let mut hash = hash;
        hash ^= hash >> 16;
        hash = hash.wrapping_mul(0x85eb_ca6b);
        hash ^= hash >> 13;
        hash = hash.wrapping_mul(0xc2b2_ae35);
        hash ^= hash >> 16;
        (hash as usize & (buckets.max(1) - 1)) * 2
    }

    /// `value` behind a shared pointer: the one a recent node already holds
    /// when it is equal, a new one otherwise.
    fn share(&mut self, value: T) -> Rc<T> {
        for recent in self.recent.iter().flatten() {
            if **recent == value {
                return recent.clone();
            }
        }
        let shared = self.find_or_keep(value);
        if let Some(slot) = self.recent.get_mut(self.turn) {
            *slot = Some(shared.clone());
        }
        self.turn = (self.turn + 1) % RECENT;
        shared
    }

    fn find_or_keep(&mut self, value: T) -> Rc<T> {
        if self.slots.is_empty() {
            self.slots.resize_with(FIRST_SLOTS, || None);
        }
        let hash = (self.hash)(&value);
        let at = self.bucket(hash);
        for slot in self.slots.iter().skip(at).take(2) {
            if let Some(shared) = slot.as_ref().filter(|shared| ***shared == value) {
                return shared.clone();
            }
        }
        let shared = Rc::new(value);
        self.keep(shared.clone(), hash);
        shared
    }

    /// Puts `shared` in its bucket: in a free slot, else after growing the
    /// table (while it may grow and is a quarter full), else in the place of the
    /// older of the two.
    fn keep(&mut self, shared: Rc<T>, hash: u32) {
        let at = self.bucket(hash);
        let free = (at..at + 2).find(|slot| self.slots.get(*slot).is_some_and(Option::is_none));
        if let Some(slot) = free.and_then(|slot| self.slots.get_mut(slot)) {
            *slot = Some(shared);
            self.held += 1;
            return;
        }
        if self.slots.len() < MOST_SLOTS && self.held * 4 >= self.slots.len() {
            let old = std::mem::take(&mut self.slots);
            self.slots.resize_with(old.len() * 2, || None);
            self.held = 0;
            for value in old.into_iter().flatten() {
                let hash = (self.hash)(&value);
                self.keep(value, hash);
            }
            return self.keep(shared, hash);
        }
        // Full bucket: the newer value moves to the second slot, the older
        // one leaves.
        let newer = self.slots.get_mut(at).and_then(Option::take);
        if let Some(slot) = self.slots.get_mut(at + 1) {
            *slot = newer;
        }
        if let Some(slot) = self.slots.get_mut(at) {
            *slot = Some(shared);
        }
    }
}

/// The styles a tree shares between its nodes: one pool per half.
#[derive(Debug)]
pub(crate) struct StylePools {
    cores: Pool<StyleCore>,
    rares: Pool<StyleRare>,
}

impl Default for StylePools {
    fn default() -> Self {
        Self {
            cores: Pool::new(hash_core),
            rares: Pool::new(hash_rare),
        }
    }
}

impl StylePools {
    /// The stored form of a style, sharing each half with the nodes that
    /// have an equal one.
    pub fn share(&mut self, core: StyleCore, rare: StyleRare) -> NodeStyle {
        NodeStyle {
            core: self.cores.share(core),
            rare: self.rares.share(rare),
        }
    }

    /// Like [`Self::share`], keeping the halves of `old` that did not change.
    pub fn share_changed(
        &mut self,
        old: &NodeStyle,
        core: StyleCore,
        rare: StyleRare,
    ) -> NodeStyle {
        NodeStyle {
            core: if *old.core == core {
                old.core.clone()
            } else {
                self.cores.share(core)
            },
            rare: if *old.rare == rare {
                old.rare.clone()
            } else {
                self.rares.share(rare)
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(width: f32) -> Style {
        Style {
            size: Size::new(Length::Points(width), Length::Auto),
            ..Style::default()
        }
    }

    /// The two halves put together are the style that was split.
    #[test]
    fn a_style_survives_being_split() {
        let mut style = sized(12.0);
        style.flex_grow = 2.0;
        style.aspect_ratio = Some(1.5);
        style.margin.set(crate::Edge::Left, Length::Points(3.0));
        style.padding.set(crate::Edge::All, Length::Percent(5.0));
        style.border.set(crate::Edge::Top, Some(1.0));
        style.inset.set(crate::Edge::End, Length::Auto);
        style.grid_row = GridPlacement {
            start: crate::GridLine::Line(2),
            end: crate::GridLine::Span(3),
        };
        let (core, rare) = style.split();
        let stored = StylePools::default().share(core, rare);
        assert_eq!(stored.whole(), style);
        assert!(stored.is(&core, &rare));
        assert_eq!(StylePools::default().share(core, rare).whole(), style);
    }

    /// A pool keeps sharing as it grows, and holds far more values than it
    /// starts with room for.
    #[test]
    fn a_pool_grows_with_what_it_holds() {
        let mut pools = StylePools::default();
        let first: Vec<NodeStyle> = (0..200)
            .map(|i| {
                let (core, rare) = sized(i as f32).split();
                pools.share(core, rare)
            })
            .collect();
        assert!(pools.cores.slots.len() > FIRST_SLOTS);
        // One edges half for the 200 styles: the pool for it stayed small.
        assert_eq!(pools.rares.slots.len(), FIRST_SLOTS);
        let mut found = 0;
        for (i, before) in first.iter().enumerate() {
            let (core, rare) = sized(i as f32).split();
            let again = pools.share(core, rare);
            let (same_core, same_rare) = again.shares_with(before);
            assert!(same_rare);
            found += usize::from(same_core);
        }
        // Buckets of two lose a few to collisions; most are found again.
        assert!(found >= 150, "{found} of 200 found again");
    }

    /// Past its largest size a pool still answers: old values leave.
    #[test]
    fn a_full_pool_lets_old_values_go() {
        let mut pools = StylePools::default();
        for i in 0..5_000 {
            let (core, rare) = sized(i as f32).split();
            assert_eq!(pools.share(core, rare).whole(), sized(i as f32));
        }
        assert_eq!(pools.cores.slots.len(), MOST_SLOTS);
    }
}
