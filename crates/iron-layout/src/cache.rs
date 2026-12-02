//! Per-node layout cache, like Yoga's: one entry for the last full layout
//! of the node and a ring of measurements. A change to a node clears its
//! cache and its ancestors' (see `LayoutTree::mark_dirty`); siblings keep
//! theirs.

use crate::flex::AvailableSpace;
use crate::length::Size;
use crate::style::Direction;

/// Measurements kept per node (Yoga keeps 8 too).
pub(crate) const MEASURES: usize = 8;

/// Everything a node's size depends on besides its own subtree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CacheKey {
    pub known: Size<Option<f32>>,
    pub available: Size<AvailableSpace>,
    pub parent: Size<Option<f32>>,
    pub direction: Direction,
    pub ignore_own_size: Size<bool>,
}

/// One cached answer, packed: a key and the size it gave. Nine of these
/// live in every node, so each is 28 bytes: the optional numbers of the key
/// are plain `f32`s with their presence in `flags`, like the kind of each
/// available space, the direction and whether the entry is in use. The
/// parent's size is not here: only a node with percentages has one in its
/// key, so the cache keeps those apart (see [`Cache`]).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Entry {
    known: [f32; 2],
    room: [f32; 2],
    size: [f32; 2],
    flags: u16,
}

const USED: u16 = 1;
const KNOWN_W: u16 = 1 << 1;
const KNOWN_H: u16 = 1 << 2;
const PARENT_W: u16 = 1 << 3;
const PARENT_H: u16 = 1 << 4;
/// Two bits per axis: 0 definite, 1 max-content, 2 min-content.
const ROOM_W: u16 = 5;
const ROOM_H: u16 = 7;
/// Two bits: 0 inherit, 1 LTR, 2 RTL.
const DIRECTION: u16 = 9;
const IGNORE_W: u16 = 1 << 11;
const IGNORE_H: u16 = 1 << 12;

impl Entry {
    fn new(key: &CacheKey, size: Size<f32>) -> Self {
        let space = |s: AvailableSpace| match s {
            AvailableSpace::Definite(v) => (v, 0u16),
            AvailableSpace::MaxContent => (0.0, 1),
            AvailableSpace::MinContent => (0.0, 2),
        };
        let ((room_w, kind_w), (room_h, kind_h)) =
            (space(key.available.width), space(key.available.height));
        let direction = match key.direction {
            Direction::Inherit => 0u16,
            Direction::Ltr => 1,
            Direction::Rtl => 2,
        };
        let bit = |on: bool, flag: u16| if on { flag } else { 0 };
        Self {
            known: [
                key.known.width.unwrap_or(0.0),
                key.known.height.unwrap_or(0.0),
            ],
            room: [room_w, room_h],
            size: [size.width, size.height],
            flags: USED
                | bit(key.known.width.is_some(), KNOWN_W)
                | bit(key.known.height.is_some(), KNOWN_H)
                | bit(key.parent.width.is_some(), PARENT_W)
                | bit(key.parent.height.is_some(), PARENT_H)
                | kind_w << ROOM_W
                | kind_h << ROOM_H
                | direction << DIRECTION
                | bit(key.ignore_own_size.width, IGNORE_W)
                | bit(key.ignore_own_size.height, IGNORE_H),
        }
    }

    fn used(&self) -> bool {
        self.flags & USED != 0
    }

    fn size(&self) -> Size<f32> {
        let [width, height] = self.size;
        Size::new(width, height)
    }

    /// The key this entry was stored with; `parent` is the parent's size
    /// kept beside it (zeros where the key had none).
    fn key(&self, parent: [f32; 2]) -> CacheKey {
        let number = |value: f32, flag: u16| (self.flags & flag != 0).then_some(value);
        let space = |value: f32, shift: u16| match (self.flags >> shift) & 3 {
            0 => AvailableSpace::Definite(value),
            1 => AvailableSpace::MaxContent,
            _ => AvailableSpace::MinContent,
        };
        let [known_w, known_h] = self.known;
        let [parent_w, parent_h] = parent;
        let [room_w, room_h] = self.room;
        CacheKey {
            known: Size::new(number(known_w, KNOWN_W), number(known_h, KNOWN_H)),
            available: Size::new(space(room_w, ROOM_W), space(room_h, ROOM_H)),
            parent: Size::new(number(parent_w, PARENT_W), number(parent_h, PARENT_H)),
            direction: match (self.flags >> DIRECTION) & 3 {
                0 => Direction::Inherit,
                1 => Direction::Ltr,
                _ => Direction::Rtl,
            },
            ignore_own_size: Size::new(self.flags & IGNORE_W != 0, self.flags & IGNORE_H != 0),
        }
    }
}

/// The cache of one node.
#[derive(Debug, Clone, Default)]
pub(crate) struct Cache {
    /// Last layout pass: its children were positioned for this key.
    layout: Entry,
    measures: [Entry; MEASURES],
    next: u8,
    /// Whether the node's width is the same whatever height is imposed on
    /// it (see `LayoutTree::width_ignores_height`): 0 not worked out yet,
    /// 1 yes, 2 no. Here, and not in the node, because it is stale exactly
    /// when the cache is: it goes with every `clear`.
    width_ignores_height: u8,
    /// The parent's size of each entry's key (the layout first, then the
    /// measurements), for the nodes whose key has one: those that use
    /// percentages. The others never allocate it.
    parents: Option<Box<[[f32; 2]; MEASURES + 1]>>,
}

/// The parent's size of a key as plain numbers, absent ones as zero.
fn parent_numbers(key: &CacheKey) -> [f32; 2] {
    [
        key.parent.width.unwrap_or(0.0),
        key.parent.height.unwrap_or(0.0),
    ]
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.0001 || (a.is_nan() && b.is_nan())
}

fn same_option(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn same_space(a: AvailableSpace, b: AvailableSpace) -> bool {
    match (a, b) {
        (AvailableSpace::Definite(a), AvailableSpace::Definite(b)) => same(a, b),
        (AvailableSpace::MaxContent, AvailableSpace::MaxContent)
        | (AvailableSpace::MinContent, AvailableSpace::MinContent) => true,
        _ => false,
    }
}

/// Whether a result computed for `cached` serves `wanted` on one axis
/// (Yoga's `canUseCachedMeasurement`, per axis):
/// - the same imposed size and room;
/// - an imposed size equal to the size the cached pass produced;
/// - a max-content result that still fits the new room;
/// - a result for a looser room that still fits a tighter one.
fn axis_reusable(
    wanted_known: Option<f32>,
    wanted_space: AvailableSpace,
    cached_known: Option<f32>,
    cached_space: AvailableSpace,
    cached_size: f32,
) -> bool {
    if same_option(wanted_known, cached_known) && same_space(wanted_space, cached_space) {
        return true;
    }
    if let Some(k) = wanted_known {
        return same(k, cached_size);
    }
    if cached_known.is_some() {
        return false;
    }
    match (wanted_space, cached_space) {
        (AvailableSpace::Definite(room), AvailableSpace::MaxContent) => {
            cached_size <= room || same(cached_size, room)
        }
        (AvailableSpace::Definite(room), AvailableSpace::Definite(old)) => {
            room < old && (cached_size <= room || same(cached_size, room))
        }
        _ => false,
    }
}

/// The same question: every input equal. The only reuse a container
/// allows (see [`Cache::get`]). Compared packed: the flags hold every
/// discrete input, and a number that is absent is zero on both sides.
fn same_question(wanted: &Entry, entry: &Entry) -> bool {
    wanted.flags == entry.flags
        && same_pair(wanted.known, entry.known)
        && same_pair(wanted.room, entry.room)
}

fn same_pair(a: [f32; 2], b: [f32; 2]) -> bool {
    let ([a0, a1], [b0, b1]) = (a, b);
    same(a0, b0) && same(a1, b1)
}

fn reusable(wanted: &CacheKey, entry: &Entry, parent: [f32; 2]) -> bool {
    let size = entry.size();
    let cached = &entry.key(parent);
    cached.direction == wanted.direction
        && cached.ignore_own_size == wanted.ignore_own_size
        && same_option(cached.parent.width, wanted.parent.width)
        && same_option(cached.parent.height, wanted.parent.height)
        && axis_reusable(
            wanted.known.width,
            wanted.available.width,
            cached.known.width,
            cached.available.width,
            size.width,
        )
        && axis_reusable(
            wanted.known.height,
            wanted.available.height,
            cached.known.height,
            cached.available.height,
            size.height,
        )
}

/// Exact match: a layout pass reuses the cached one only when its children
/// were positioned for exactly the same inputs, or for an imposed size
/// equal to the one the cached pass produced.
fn layout_reusable(wanted: &CacheKey, entry: &Entry, parent: [f32; 2]) -> bool {
    let size = entry.size();
    let cached = &entry.key(parent);
    let axis = |wk: Option<f32>, ws: AvailableSpace, ck: Option<f32>, cs: AvailableSpace, size| {
        (same_option(wk, ck) && same_space(ws, cs)) || wk.is_some_and(|k| same(k, size))
    };
    cached.direction == wanted.direction
        && cached.ignore_own_size == wanted.ignore_own_size
        && same_option(cached.parent.width, wanted.parent.width)
        && same_option(cached.parent.height, wanted.parent.height)
        && axis(
            wanted.known.width,
            wanted.available.width,
            cached.known.width,
            cached.available.width,
            size.width,
        )
        && axis(
            wanted.known.height,
            wanted.available.height,
            cached.known.height,
            cached.available.height,
            size.height,
        )
}

impl Cache {
    /// Forgets the last layout pass (the measurements stay).
    pub fn forget_layout(&mut self) {
        self.layout = Entry::default();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// What the last layout pass was given from outside the node: the
    /// direction it inherited and, for a node that uses percentages, the
    /// width they resolve against. `None` before the first layout.
    pub fn layout_base(&self) -> Option<(Direction, Option<f32>)> {
        if !self.layout.used() {
            return None;
        }
        let parent = self
            .parents
            .as_ref()
            .and_then(|parents| parents.first().copied())
            .unwrap_or([0.0, 0.0]);
        let key = self.layout.key(parent);
        Some((key.direction, key.parent.width))
    }

    /// What was worked out about the width and the height, if anything.
    pub fn width_ignores_height(&self) -> Option<bool> {
        match self.width_ignores_height {
            0 => None,
            known => Some(known == 1),
        }
    }

    pub fn set_width_ignores_height(&mut self, ignores: bool) {
        self.width_ignores_height = if ignores { 1 } else { 2 };
    }

    /// A cached size for `key`. A layout pass (`perform`) only takes the
    /// layout entry; a measurement also takes the measurements.
    ///
    /// `leaf` says the node has no children. Only a leaf may answer a
    /// question from the answer to another one (an imposed size equal to
    /// the cached one, a max-content result that still fits, a looser room
    /// that still fits): its size is a function of the width it gets. A
    /// container that reaches the same width from another question may
    /// have laid its children out differently (percentages that resolved or
    /// not, items measured at their base sizes), so it only reuses the
    /// answer to the very same question, as Yoga does.
    pub fn get(&self, key: &CacheKey, perform: bool, leaf: bool) -> Option<Size<f32>> {
        let layout = Some(&self.layout).filter(|e| e.used());
        if let Some(entry) = layout.filter(|e| layout_reusable(key, e, self.parent(0))) {
            return Some(entry.size());
        }
        if perform {
            return None;
        }
        if leaf {
            if let Some(entry) = layout.filter(|e| reusable(key, e, self.parent(0))) {
                return Some(entry.size());
            }
            return self
                .measures
                .iter()
                .enumerate()
                .filter(|(_, e)| e.used())
                .find(|(at, e)| reusable(key, e, self.parent(at + 1)))
                .map(|(_, e)| e.size());
        }
        // An unused entry has no flags, so it never equals a packed key.
        let wanted = Entry::new(key, Size::new(0.0, 0.0));
        // The flags say whether the key has a parent size: only then is
        // there one to compare.
        let with_parent = wanted.flags & (PARENT_W | PARENT_H) != 0;
        let parent = parent_numbers(key);
        let same_parent = |at: usize| !with_parent || same_pair(parent, self.parent(at));
        if same_question(&wanted, &self.layout) && same_parent(0) {
            return Some(self.layout.size());
        }
        self.measures
            .iter()
            .enumerate()
            .find(|(at, e)| same_question(&wanted, e) && same_parent(at + 1))
            .map(|(_, e)| e.size())
    }

    /// The parent's size kept for entry `at` (0 is the layout).
    fn parent(&self, at: usize) -> [f32; 2] {
        self.parents
            .as_ref()
            .and_then(|parents| parents.get(at).copied())
            .unwrap_or_default()
    }

    pub fn store(&mut self, key: CacheKey, size: Size<f32>, perform: bool) {
        let entry = Entry::new(&key, size);
        let at = if perform {
            self.layout = entry;
            0
        } else {
            let at = usize::from(self.next);
            if let Some(slot) = self.measures.get_mut(at) {
                *slot = entry;
            }
            self.next = (self.next + 1) % MEASURES as u8;
            at + 1
        };
        if key.parent.width.is_some() || key.parent.height.is_some() {
            let parents = self.parents.get_or_insert_with(Default::default);
            if let Some(slot) = parents.get_mut(at) {
                *slot = parent_numbers(&key);
            }
        }
    }
}

/// Work counters of a [`crate::LayoutTree`], since the last
/// [`crate::LayoutTree::reset_stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayoutStats {
    /// Calls to `compute_layout`.
    pub passes: u64,
    /// Nodes sized or laid out by the algorithm (cache misses).
    pub nodes_computed: u64,
    /// Sizes or layouts taken from the cache.
    pub cache_hits: u64,
    /// Calls to measure functions.
    pub measure_calls: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packed entry gives back the key it was made from, whatever
    /// is present or absent in it. Mutation testing showed nothing checked
    /// the packing bit by bit.
    #[test]
    fn a_packed_entry_gives_back_its_key() {
        let numbers = [None, Some(0.0), Some(7.5)];
        let spaces = [
            AvailableSpace::Definite(0.0),
            AvailableSpace::Definite(120.0),
            AvailableSpace::MaxContent,
            AvailableSpace::MinContent,
        ];
        let directions = [Direction::Inherit, Direction::Ltr, Direction::Rtl];
        let mut checked = 0;
        for (i, known_w) in numbers.iter().enumerate() {
            for (j, known_h) in numbers.iter().enumerate() {
                for (k, room_w) in spaces.iter().enumerate() {
                    for (l, room_h) in spaces.iter().enumerate() {
                        // The other inputs rotate: every value of each one
                        // shows up with every value of the loops above.
                        let turn = i + j + k + l;
                        let pick = |at: usize| numbers.get(at % 3).copied().flatten();
                        let key = CacheKey {
                            known: Size::new(*known_w, *known_h),
                            available: Size::new(*room_w, *room_h),
                            parent: Size::new(pick(turn), pick(turn / 3 + j)),
                            direction: directions
                                .get(turn % 3)
                                .copied()
                                .unwrap_or(Direction::Inherit),
                            ignore_own_size: Size::new(turn % 2 == 0, turn % 4 < 2),
                        };
                        let entry = Entry::new(&key, Size::new(3.0, 4.0));
                        assert!(entry.used());
                        assert_eq!(entry.key(parent_numbers(&key)), key);
                        assert_eq!(entry.size(), Size::new(3.0, 4.0));
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 144);
        assert!(!Entry::default().used());
    }

    /// Each input alone makes two questions different.
    #[test]
    fn one_different_input_is_another_question() {
        let base = CacheKey {
            known: Size::new(Some(10.0), None),
            available: Size::new(AvailableSpace::Definite(100.0), AvailableSpace::MaxContent),
            parent: Size::new(Some(200.0), None),
            direction: Direction::Ltr,
            ignore_own_size: Size::new(false, false),
        };
        let entry = |key: &CacheKey| Entry::new(key, Size::new(0.0, 0.0));
        assert!(same_question(&entry(&base), &entry(&base)));
        let others = [
            CacheKey {
                known: Size::new(Some(11.0), None),
                ..base
            },
            CacheKey {
                known: Size::new(None, None),
                ..base
            },
            CacheKey {
                known: Size::new(Some(10.0), Some(0.0)),
                ..base
            },
            CacheKey {
                available: Size::new(AvailableSpace::Definite(101.0), AvailableSpace::MaxContent),
                ..base
            },
            CacheKey {
                available: Size::new(AvailableSpace::Definite(100.0), AvailableSpace::MinContent),
                ..base
            },
            CacheKey {
                parent: Size::new(Some(200.0), Some(0.0)),
                ..base
            },
            CacheKey {
                parent: Size::new(None, None),
                ..base
            },
            CacheKey {
                direction: Direction::Rtl,
                ..base
            },
            CacheKey {
                ignore_own_size: Size::new(true, false),
                ..base
            },
            CacheKey {
                ignore_own_size: Size::new(false, true),
                ..base
            },
        ];
        for other in &others {
            assert!(!same_question(&entry(&base), &entry(other)), "{other:?}");
        }
    }
}

#[cfg(test)]
mod parent_tests {
    use super::*;

    /// The parent's size is part of the question even though it is
    /// kept beside the entries, and a node without percentages never
    /// allocates room for it.
    #[test]
    fn the_parent_size_kept_aside_is_still_part_of_the_question() {
        let key = |parent: Option<f32>| CacheKey {
            known: Size::new(None, None),
            available: Size::new(AvailableSpace::Definite(100.0), AvailableSpace::MaxContent),
            parent: Size::new(parent, None),
            direction: Direction::Ltr,
            ignore_own_size: Size::new(false, false),
        };
        let mut cache = Cache::default();
        cache.store(key(None), Size::new(1.0, 1.0), false);
        assert!(cache.parents.is_none(), "no percentages, no parent sizes");
        assert_eq!(
            cache.get(&key(None), false, false),
            Some(Size::new(1.0, 1.0))
        );
        assert_eq!(cache.get(&key(Some(200.0)), false, false), None);

        cache.store(key(Some(200.0)), Size::new(2.0, 2.0), false);
        cache.store(key(Some(300.0)), Size::new(3.0, 3.0), true);
        for leaf in [false, true] {
            assert_eq!(
                cache.get(&key(Some(200.0)), false, leaf),
                Some(Size::new(2.0, 2.0))
            );
            assert_eq!(
                cache.get(&key(Some(300.0)), false, leaf),
                Some(Size::new(3.0, 3.0))
            );
            assert_eq!(cache.get(&key(Some(250.0)), false, leaf), None);
        }
        assert_eq!(
            cache.get(&key(Some(300.0)), true, false),
            Some(Size::new(3.0, 3.0))
        );
        assert_eq!(cache.get(&key(Some(200.0)), true, false), None);
    }
}
