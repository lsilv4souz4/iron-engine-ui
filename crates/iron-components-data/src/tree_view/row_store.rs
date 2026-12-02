//! The visible rows of a tree, in blocks.
//!
//! The rows were one `Vec` with each row's parent stored as an index, and a
//! map from node to index. Opening or closing a folder shifts every row
//! below it, so all of that was rebuilt: about 2.6 s with 10 million rows
//! open. Here the rows live in blocks of at most [`BLOCK`] rows, the map
//! points a node at its block (an id that does not move when rows before it
//! are added or removed), and a parent is found by walking back to the
//! nearest row one level up, skipping whole blocks whose rows are all
//! deeper. Replacing a run of rows costs the rows replaced plus one pass
//! over the block starts, whatever the length of the tree.
//!
//! A block whose rows are consecutive node ids (`n`, `n + 1`, ...:
//! the children a provider numbers in order) is one entry of an ordered
//! map by its first id; only the other blocks put each row in the hash
//! map. With 10 million rows open the hash map cost about 590 ms of the
//! first frame's 760, one cache miss per row.
//!
//! Such a block does not store its rows either
//! when they are a run of siblings (see [`Rows::Run`]): the first frame of
//! 10 million open rows wrote 400 MB of rows (about 170 ms, most of it the
//! page faults of that memory).

use super::*;
use std::collections::BTreeMap;

/// Most rows in a block (half of it after a split).
pub(crate) const BLOCK: usize = 1024;

/// How a block keeps its rows.
#[derive(Debug, Clone)]
enum Rows {
    /// Every row stored.
    List(Vec<FlatRow>),
    /// An optional `head` row, then `len` rows of a run: row `k` of the
    /// run is `first` with `id + k` and `pos + k` (siblings numbered in
    /// order, same level, size and flags: the leaves of an opened folder).
    /// A folder and its children cost two rows here, not one per child.
    Run {
        head: Option<FlatRow>,
        first: FlatRow,
        len: usize,
    },
}

impl Default for Rows {
    fn default() -> Self {
        Rows::List(Vec::new())
    }
}

/// Whether `next` follows `last` in a run.
fn continues(last: &FlatRow, next: &FlatRow) -> bool {
    last.id.checked_add(1) == Some(next.id)
        && last.pos.checked_add(1) == Some(next.pos)
        && last.level == next.level
        && last.size == next.size
        && last.branch == next.branch
        && last.loading == next.loading
}

/// A broken run shorter than this becomes a list (a mixed tree keeps a few
/// long blocks, not one per row); a longer one ends its block.
const MIN_RUN: usize = 8;

/// What [`Rows::push`] does with a row that breaks a run.
enum Break {
    Extend,
    Head,
    Seal,
    List,
}

impl Rows {
    fn len(&self) -> usize {
        match self {
            Rows::List(rows) => rows.len(),
            Rows::Run { head, len, .. } => usize::from(head.is_some()) + len,
        }
    }

    fn get(&self, i: usize) -> Option<FlatRow> {
        match self {
            Rows::List(rows) => rows.get(i).copied(),
            Rows::Run { head, first, len } => {
                let k = match head {
                    Some(h) if i == 0 => return Some(*h),
                    Some(_) => i - 1,
                    None => i,
                };
                (k < *len).then(|| FlatRow {
                    id: first.id + k as NodeId,
                    pos: first.pos + k,
                    ..*first
                })
            }
        }
    }

    fn first(&self) -> Option<FlatRow> {
        self.get(0)
    }

    fn last(&self) -> Option<FlatRow> {
        self.len().checked_sub(1).and_then(|i| self.get(i))
    }

    fn iter(&self) -> impl Iterator<Item = FlatRow> + '_ {
        (0..self.len()).filter_map(move |i| self.get(i))
    }

    /// The rows as a list (a run is written out).
    fn into_vec(self) -> Vec<FlatRow> {
        match self {
            Rows::List(rows) => rows,
            run @ Rows::Run { .. } => run.iter().collect(),
        }
    }

    /// The compact form of `rows`: a run (with a head) when they make one.
    fn from_vec(rows: Vec<FlatRow>) -> Self {
        let run_from = |start: usize| {
            rows.get(start..).is_some_and(|r| {
                r.len() >= 2 && r.iter().zip(r.iter().skip(1)).all(|(a, b)| continues(a, b))
            })
        };
        if run_from(0) {
            if let Some(first) = rows.first() {
                return Rows::Run {
                    head: None,
                    first: *first,
                    len: rows.len(),
                };
            }
        }
        if run_from(1) {
            if let (Some(head), Some(first)) = (rows.first(), rows.get(1)) {
                return Rows::Run {
                    head: Some(*head),
                    first: *first,
                    len: rows.len() - 1,
                };
            }
        }
        Rows::List(rows)
    }

    /// Appends `row`; `false` (nothing changed) when the block should end
    /// and `row` start a new one: a long run that `row` breaks.
    fn push(&mut self, row: FlatRow) -> bool {
        let action = match self {
            Rows::List(rows) if rows.is_empty() => {
                *self = Rows::Run {
                    head: None,
                    first: row,
                    len: 1,
                };
                return true;
            }
            Rows::List(rows) => {
                rows.push(row);
                return true;
            }
            Rows::Run { head, first, len } => {
                let last = FlatRow {
                    id: first.id + (*len as NodeId - 1),
                    pos: first.pos + (*len - 1),
                    ..*first
                };
                if continues(&last, &row) {
                    Break::Extend
                } else if head.is_none() && *len == 1 {
                    Break::Head
                } else if *len >= MIN_RUN {
                    Break::Seal
                } else {
                    Break::List
                }
            }
        };
        match action {
            Break::Extend => {
                if let Rows::Run { len, .. } = self {
                    *len += 1;
                }
            }
            // A folder, then its first child: the folder is the head.
            Break::Head => {
                if let Rows::Run { head, first, .. } = self {
                    *head = Some(*first);
                    *first = row;
                }
            }
            Break::Seal => return false,
            Break::List => {
                let mut rows = std::mem::take(self).into_vec();
                rows.push(row);
                *self = Rows::List(rows);
            }
        }
        true
    }
}

#[derive(Debug, Default)]
struct Block {
    /// Stable id: the node map points here, and it does not change while
    /// the block lives.
    id: u32,
    rows: Rows,
    /// Lowest `level` of the rows (`usize::MAX` when empty).
    min_level: usize,
    /// The rows are consecutive node ids (row `i` is node
    /// `first + i`); true for an empty block.
    dense: bool,
}

impl Block {
    fn new(id: u32, rows: Vec<FlatRow>) -> Self {
        let min_level = rows.iter().map(|r| r.level).min().unwrap_or(usize::MAX);
        let dense = consecutive(&rows);
        Self {
            id,
            rows: Rows::from_vec(rows),
            min_level,
            dense,
        }
    }

    /// Row of `node` in a dense block.
    fn dense_row(&self, node: NodeId) -> Option<usize> {
        let first = self.rows.first()?.id;
        let at = usize::try_from(node.checked_sub(first)?).ok()?;
        (at < self.rows.len()).then_some(at)
    }

    /// Position in the block of the last row before `before` that `pred`
    /// takes.
    fn rposition_before(&self, before: usize, pred: impl Fn(&FlatRow) -> bool) -> Option<usize> {
        (0..before.min(self.rows.len()))
            .rev()
            .find(|&i| self.rows.get(i).is_some_and(|r| pred(&r)))
    }

    /// Position of the first row from `from` on that `pred` takes.
    fn position_from(&self, from: usize, pred: impl Fn(&FlatRow) -> bool) -> Option<usize> {
        (from..self.rows.len()).find(|&i| self.rows.get(i).is_some_and(|r| pred(&r)))
    }
}

/// Row `i` is node `rows[0].id + i`.
fn consecutive(rows: &[FlatRow]) -> bool {
    let Some(first) = rows.first().map(|r| r.id) else {
        return true;
    };
    rows.iter()
        .enumerate()
        .all(|(i, r)| first.checked_add(i as u64) == Some(r.id))
}

/// The block of each listed node.
#[derive(Debug, Default)]
struct NodeIndex {
    /// Dense blocks by first node: (block id, rows).
    dense: BTreeMap<NodeId, (u32, u32)>,
    /// The rows of the other blocks (with the id hasher).
    by_node: HashMap<NodeId, u32, IdBuildHasher>,
}

impl NodeIndex {
    fn dense_listing(&self, node: NodeId) -> Option<u32> {
        let (first, (block, len)) = self.dense.range(..=node).next_back()?;
        (node - first < u64::from(*len)).then_some(*block)
    }

    fn listing(&self, node: NodeId) -> Option<u32> {
        self.by_node
            .get(&node)
            .copied()
            .or_else(|| self.dense_listing(node))
    }

    /// How many of the nodes `first..first + n` are listed already.
    fn listed_in_run(&self, first: NodeId, n: usize) -> usize {
        let end = first.saturating_add(n as u64);
        let mut count = 0;
        // Dense runs do not overlap one another (a second listing makes
        // the tree rebuild every row), so the walk stops at the first
        // run that ends before `first`.
        for (start, (_, len)) in self.dense.range(..end).rev() {
            let stop = start.saturating_add(u64::from(*len));
            if stop <= first {
                break;
            }
            count += (stop.min(end) - (*start).max(first)) as usize;
        }
        if self.by_node.len() < n {
            count += self
                .by_node
                .keys()
                .filter(|k| (first..end).contains(*k))
                .count();
        } else {
            count += (first..end)
                .filter(|k| self.by_node.contains_key(k))
                .count();
        }
        count
    }

    /// Indexes the rows of block `id`; returns how many were listed already.
    fn add(&mut self, id: u32, rows: &Rows, dense: bool) -> usize {
        if dense {
            let Some(first) = rows.first().map(|r| r.id) else {
                return 0;
            };
            let listed = self.listed_in_run(first, rows.len());
            self.dense.insert(first, (id, rows.len() as u32));
            return listed;
        }
        self.add_rows(id, rows.iter())
    }

    /// Indexes `rows` of block `id` one by one.
    fn add_rows(&mut self, id: u32, rows: impl Iterator<Item = FlatRow>) -> usize {
        let mut listed = 0;
        for row in rows {
            let elsewhere = self.dense_listing(row.id).is_some();
            if self.by_node.insert(row.id, id).is_some() || elsewhere {
                listed += 1;
            }
        }
        listed
    }

    /// Forgets the rows of block `id` (an entry naming another block, a
    /// second listing, stays).
    fn remove(&mut self, id: u32, rows: &Rows, dense: bool) {
        if dense {
            if let Some(first) = rows.first().map(|r| r.id) {
                if self.dense.get(&first).is_some_and(|(b, _)| *b == id) {
                    self.dense.remove(&first);
                }
            }
            return;
        }
        for row in rows.iter() {
            if self.by_node.get(&row.id) == Some(&id) {
                self.by_node.remove(&row.id);
            }
        }
    }
}

/// Visible rows of a tree in display order, by position or by node.
#[derive(Debug, Default)]
pub(crate) struct RowStore {
    /// Blocks in display order; none is empty.
    blocks: Vec<Block>,
    /// First row of each block (same order as `blocks`).
    starts: Vec<usize>,
    /// Position in `blocks` by block id.
    rank: Vec<u32>,
    /// Block ids no block uses (reused before new ones).
    free: Vec<u32>,
    /// Block of each node, but those of the open block.
    index: NodeIndex,
    /// The last block is being filled by [`push`](Self::push): its
    /// rows enter `index` when it is full (or another change comes), and
    /// while they are consecutive they are found through the block itself.
    open: bool,
    /// Rows whose node was already listed (a provider that lists a node in
    /// two places): the node map then names only one of them.
    duplicates: usize,
    len: usize,
}

impl RowStore {
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Rows whose node appears earlier as well (see the field).
    pub(crate) fn duplicates(&self) -> usize {
        let open = self
            .open_dense()
            .and_then(|b| Some(self.index.listed_in_run(b.rows.first()?.id, b.rows.len())))
            .unwrap_or(0);
        self.duplicates + open
    }

    /// The open block while its rows are consecutive.
    fn open_dense(&self) -> Option<&Block> {
        self.blocks.last().filter(|b| self.open && b.dense)
    }

    /// The open block enters the index.
    fn seal(&mut self) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        if let Some(last) = self.blocks.last().filter(|b| b.dense) {
            self.duplicates += self.index.add(last.id, &last.rows, true);
        }
    }

    /// Block id listing `node`.
    fn block_of(&self, node: NodeId) -> Option<u32> {
        if let Some(b) = self.open_dense().filter(|b| b.dense_row(node).is_some()) {
            return Some(b.id);
        }
        self.index.listing(node)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn alloc_id(&mut self) -> u32 {
        if let Some(id) = self.free.pop() {
            return id;
        }
        let id = self.rank.len() as u32;
        self.rank.push(0);
        id
    }

    /// Block holding row `index` and the row's place in it.
    fn locate(&self, index: usize) -> Option<(usize, usize)> {
        if index >= self.len {
            return None;
        }
        let block = self
            .starts
            .partition_point(|s| *s <= index)
            .checked_sub(1)?;
        Some((block, index - self.starts.get(block)?))
    }

    pub(crate) fn get(&self, index: usize) -> Option<FlatRow> {
        let (block, at) = self.locate(index)?;
        self.blocks.get(block)?.rows.get(at)
    }

    /// A new empty block at the end, being filled by `push`.
    fn open_block(&mut self) {
        self.seal();
        let id = self.alloc_id();
        if let Some(r) = self.rank.get_mut(id as usize) {
            *r = self.blocks.len() as u32;
        }
        self.starts.push(self.len);
        self.blocks.push(Block::new(id, Vec::new()));
        self.open = true;
    }

    /// Appends a row (the full rebuild).
    pub(crate) fn push(&mut self, row: FlatRow) {
        let full = self.blocks.last().is_none_or(|b| b.rows.len() >= BLOCK);
        if full {
            self.open_block();
        } else if !self.open {
            // The last block came from `splice`: it is filled from here.
            if let Some(last) = self.blocks.last() {
                if last.dense {
                    self.index.remove(last.id, &last.rows, true);
                }
            }
            self.open = true;
        }
        let accepted = self
            .blocks
            .last_mut()
            .is_some_and(|block| block.rows.len() == 0 || Self::fits(block, &row));
        if !accepted {
            // A long run that this row breaks ends its block.
            self.open_block();
        }
        let Some(block) = self.blocks.last_mut() else {
            return;
        };
        block.min_level = block.min_level.min(row.level);
        let next = block.rows.last().map(|r| r.id.checked_add(1));
        if block.dense && next.is_some_and(|n| n != Some(row.id)) {
            // No longer consecutive: its rows go to the node map.
            block.dense = false;
            self.duplicates += self.index.add(block.id, &block.rows, false);
        }
        if !block.dense {
            self.duplicates += self.index.add_rows(block.id, std::iter::once(row));
        }
        let pushed = block.rows.push(row);
        debug_assert!(pushed, "a block accepts the row it was checked for");
        self.len += 1;
    }

    /// Whether `row` goes on `block` (a long run it breaks does not).
    fn fits(block: &Block, row: &FlatRow) -> bool {
        match &block.rows {
            Rows::Run { head, first, len } => {
                let last = FlatRow {
                    id: first.id + (*len as NodeId - 1),
                    pos: first.pos + (*len - 1),
                    ..*first
                };
                continues(&last, row) || (head.is_none() && *len == 1) || *len < MIN_RUN
            }
            Rows::List(_) => true,
        }
    }

    /// Whether `node` is listed.
    pub(crate) fn contains(&self, node: NodeId) -> bool {
        self.block_of(node).is_some()
    }

    /// Visible row of `node` (its last listing when it has several).
    pub(crate) fn position(&self, node: NodeId) -> Option<usize> {
        let id = self.block_of(node)?;
        let block = *self.rank.get(id as usize)? as usize;
        let blk = self.blocks.get(block)?;
        let at = if blk.dense {
            blk.dense_row(node)?
        } else {
            blk.rposition_before(usize::MAX, |r| r.id == node)?
        };
        Some(self.starts.get(block)? + at)
    }

    /// Every row in display order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = FlatRow> + '_ {
        self.blocks.iter().flat_map(|b| b.rows.iter())
    }

    /// Rows from `start` on, with their positions.
    pub(crate) fn iter_from(&self, start: usize) -> impl Iterator<Item = (usize, FlatRow)> + '_ {
        let first = self.locate(start).map_or(self.blocks.len(), |(b, _)| b);
        self.blocks
            .iter()
            .zip(self.starts.iter())
            .skip(first)
            .flat_map(move |(b, s)| {
                let from = start.saturating_sub(*s);
                (from..b.rows.len()).filter_map(move |i| Some((s + i, b.rows.get(i)?)))
            })
    }

    /// The parent row of `index`: the nearest row above it one level up.
    pub(crate) fn parent_of(&self, index: usize) -> Option<usize> {
        let (block, at) = self.locate(index)?;
        let blk = self.blocks.get(block)?;
        let level = blk.rows.get(at)?.level;
        if level <= 1 {
            return None;
        }
        if let Some(i) = blk.rposition_before(at, |r| r.level < level) {
            return Some(self.starts.get(block)? + i);
        }
        for b in (0..block).rev() {
            let blk = self.blocks.get(b)?;
            if blk.min_level >= level {
                continue;
            }
            let i = blk.rposition_before(usize::MAX, |r| r.level < level)?;
            return Some(self.starts.get(b)? + i);
        }
        None
    }

    /// One past the last row under `index` (its visible descendants).
    pub(crate) fn subtree_end(&self, index: usize) -> usize {
        let Some((block, at)) = self.locate(index) else {
            return index;
        };
        let Some(level) = self
            .blocks
            .get(block)
            .and_then(|b| b.rows.get(at))
            .map(|r| r.level)
        else {
            return index;
        };
        for (b, blk) in self.blocks.iter().enumerate().skip(block) {
            let from = if b == block { at + 1 } else { 0 };
            if b != block && blk.min_level > level {
                continue;
            }
            let start = self.starts.get(b).copied().unwrap_or(self.len);
            if let Some(i) = blk.position_from(from, |r| r.level <= level) {
                return start + i;
            }
        }
        self.len
    }

    /// Positions of the rows that share the parent of `index` (itself
    /// included), in order.
    pub(crate) fn siblings_of(&self, index: usize) -> Vec<usize> {
        let Some(level) = self.get(index).map(|r| r.level) else {
            return Vec::new();
        };
        let (start, end) = match self.parent_of(index) {
            Some(p) => (p + 1, self.subtree_end(p)),
            None => (0, self.len),
        };
        let mut out = Vec::new();
        let first = self.locate(start).map_or(self.blocks.len(), |(b, _)| b);
        for (blk, s) in self.blocks.iter().zip(self.starts.iter()).skip(first) {
            if *s >= end {
                break;
            }
            if blk.min_level > level {
                continue;
            }
            for (i, r) in blk.rows.iter().enumerate() {
                let at = s + i;
                if at >= start && at < end && r.level == level {
                    out.push(at);
                }
            }
        }
        out
    }

    /// Replaces the `remove` rows from `at` with `rows`; returns the rows
    /// taken out. Costs the rows of the blocks touched plus one pass over
    /// the block starts.
    pub(crate) fn splice(&mut self, at: usize, remove: usize, rows: Vec<FlatRow>) -> Vec<FlatRow> {
        let at = at.min(self.len);
        let end = at.saturating_add(remove).min(self.len);
        // Blocks `first..last` hold the replaced run (or, for a pure
        // insertion, the block the rows go into); their rows before `at`
        // and from `end` on are kept.
        let (first, last) = if self.blocks.is_empty() {
            (0, 0)
        } else {
            let first = self.locate(at).map_or(self.blocks.len() - 1, |(b, _)| b);
            let last = match end
                .checked_sub(1)
                .filter(|_| end > at)
                .and_then(|e| self.locate(e))
            {
                Some((b, _)) => b + 1,
                None => first + 1,
            };
            (first, last)
        };
        self.seal();
        let base = self.starts.get(first).copied().unwrap_or(0);
        let old: Vec<Block> = self.blocks.drain(first..last).collect();
        let old_ids: Vec<u32> = old.iter().map(|b| b.id).collect();
        for block in &old {
            self.index.remove(block.id, &block.rows, block.dense);
        }
        let mut head = Vec::with_capacity(at - base);
        let mut tail = Vec::new();
        let mut removed = Vec::with_capacity(end - at);
        let mut cursor = base;
        for block in old {
            for row in block.rows.into_vec() {
                if cursor < at {
                    head.push(row);
                } else if cursor < end {
                    removed.push(row);
                } else {
                    tail.push(row);
                }
                cursor += 1;
            }
        }
        let mut merged = head;
        merged.reserve(rows.len() + tail.len());
        merged.extend(rows);
        merged.extend(tail);
        // Even chunks of at most BLOCK rows.
        let total = merged.len();
        let chunks = total.div_ceil(BLOCK);
        let per = total.div_ceil(chunks.max(1)).max(1);
        let mut fresh = Vec::with_capacity(chunks);
        let mut rest = merged.into_iter();
        for _ in 0..chunks {
            let chunk: Vec<FlatRow> = rest.by_ref().take(per).collect();
            let id = self.alloc_id();
            let block = Block::new(id, chunk);
            // The run's entries are gone: one left is a second listing.
            self.duplicates += self.index.add(id, &block.rows, block.dense);
            fresh.push(block);
        }
        // Freed only now: a new block never takes an id of this run, so an
        // entry naming one of them is known to be from this run.
        self.free.extend(old_ids.iter().copied());
        self.blocks.splice(first..first, fresh);
        self.reindex();
        removed
    }

    /// Block starts and ranks again (one pass over the blocks).
    fn reindex(&mut self) {
        self.starts.clear();
        let mut start = 0;
        for (i, b) in self.blocks.iter().enumerate() {
            self.starts.push(start);
            start += b.rows.len();
            if let Some(r) = self.rank.get_mut(b.id as usize) {
                *r = i as u32;
            }
        }
        self.len = start;
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn row(id: NodeId, level: usize) -> FlatRow {
        FlatRow {
            id,
            level,
            pos: 1,
            size: 1,
            branch: false,
            loading: false,
        }
    }

    /// The parent and subtree end by the plain definition.
    fn model_parent(rows: &[FlatRow], i: usize) -> Option<usize> {
        let level = rows[i].level;
        (0..i).rev().find(|j| rows[*j].level < level)
    }

    fn model_end(rows: &[FlatRow], i: usize) -> usize {
        let level = rows[i].level;
        (i + 1..rows.len())
            .find(|j| rows[*j].level <= level)
            .unwrap_or(rows.len())
    }

    fn check(store: &RowStore, model: &[FlatRow]) {
        assert_eq!(store.len(), model.len());
        let all: Vec<FlatRow> = store.iter().collect();
        assert_eq!(all, model);
        for (i, r) in model.iter().enumerate() {
            assert_eq!(store.get(i), Some(*r));
            assert_eq!(store.position(r.id), Some(i), "node {}", r.id);
            assert_eq!(store.parent_of(i), model_parent(model, i), "parent of {i}");
            assert_eq!(store.subtree_end(i), model_end(model, i), "end of {i}");
        }
        let from: Vec<usize> = store.iter_from(model.len() / 2).map(|(i, _)| i).collect();
        assert_eq!(from, (model.len() / 2..model.len()).collect::<Vec<_>>());
    }

    fn step(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed >> 33
    }

    /// A valid preorder: each row at most one level below the previous.
    /// With `gap` > 0, about one id in `gap` is skipped (blocks of
    /// ids that are not consecutive).
    fn preorder(
        next_id: &mut NodeId,
        n: usize,
        start: usize,
        seed: &mut u64,
        gap: u64,
    ) -> Vec<FlatRow> {
        let mut out = Vec::new();
        let mut level = start;
        for _ in 0..n {
            match step(seed) % 3 {
                0 if !out.is_empty() => level += 1,
                1 if level > start => level -= 1,
                _ => {}
            }
            out.push(row(*next_id, level));
            *next_id += 1;
            if gap > 0 && step(seed).is_multiple_of(gap) {
                *next_id += 1;
            }
        }
        out
    }

    /// Random subtree replacements (what opening and closing do)
    /// checked against a plain `Vec`, across block splits and merges.
    /// With consecutive ids (dense blocks), ids with a gap now and
    /// then (some blocks dense), and many gaps (none dense).
    #[test]
    fn random_subtree_replacements_match_a_plain_list() {
        for gap in [0, 3000, 4] {
            replacements_match_a_plain_list(gap);
        }
    }

    fn replacements_match_a_plain_list(gap: u64) {
        let mut seed = 7u64;
        let mut next = 0;
        let mut model = preorder(&mut next, 3000, 1, &mut seed, gap);
        let mut store = RowStore::default();
        for r in &model {
            store.push(*r);
        }
        check(&store, &model);
        for round in 0..200 {
            let i = step(&mut seed) as usize % model.len().max(1);
            let end = model_end(&model, i);
            let n = if round % 3 == 0 {
                0
            } else {
                step(&mut seed) as usize % 2500
            };
            let fresh = preorder(&mut next, n, model[i].level + 1, &mut seed, gap);
            let taken = store.splice(i + 1, end - i - 1, fresh.clone());
            let expected: Vec<FlatRow> = model.splice(i + 1..end, fresh).collect();
            assert_eq!(taken, expected);
            if round % 10 == 0 {
                check(&store, &model);
            }
        }
        check(&store, &model);
        assert_eq!(store.duplicates(), 0);
        let at = model.iter().position(|r| r.level == 2).unwrap_or(0);
        let p = model_parent(&model, at);
        let want: Vec<usize> = (0..model.len())
            .filter(|j| model[*j].level == model[at].level && model_parent(&model, *j) == p)
            .collect();
        assert_eq!(store.siblings_of(at), want);
        // Down to nothing and back.
        let len = store.len();
        store.splice(0, len, Vec::new());
        assert!(store.is_empty());
        store.splice(0, 0, vec![row(1, 1), row(2, 2)]);
        assert_eq!(store.parent_of(1), Some(0));
        assert_eq!(store.position(2), Some(1));
    }

    #[test]
    fn a_second_listing_is_counted() {
        let mut store = RowStore::default();
        store.push(row(1, 1));
        store.push(row(2, 2));
        store.push(row(1, 2));
        assert_eq!(store.duplicates(), 1);
        let mut store = RowStore::default();
        store.push(row(1, 1));
        store.splice(1, 0, vec![row(1, 2)]);
        assert_eq!(store.duplicates(), 1);
    }

    /// A second listing found against a dense block: by a later
    /// open block, by a row that breaks a block's run, and by a splice.
    #[test]
    fn a_second_listing_of_a_dense_block_is_counted() {
        let full = |store: &mut RowStore| {
            for id in 0..BLOCK as NodeId {
                store.push(row(id, 1));
            }
        };
        let mut store = RowStore::default();
        full(&mut store);
        assert_eq!(store.duplicates(), 0);
        store.push(row(500, 1));
        store.push(row(501, 1));
        assert_eq!(store.duplicates(), 2, "an open run over a sealed one");
        store.push(row(7, 1));
        assert_eq!(store.duplicates(), 3, "a row out of the run");
        let mut store = RowStore::default();
        full(&mut store);
        store.splice(3, 0, vec![row(10, 2)]);
        assert_eq!(store.duplicates(), 1, "a splice");
        // Pushing after a splice extends its last block.
        let mut store = RowStore::default();
        store.splice(0, 0, vec![row(40, 1), row(41, 1)]);
        store.push(row(42, 1));
        store.push(row(50, 1));
        assert_eq!(store.duplicates(), 0);
        for (i, id) in [40, 41, 42, 50].into_iter().enumerate() {
            assert_eq!(store.position(id), Some(i));
        }
        assert!(!store.contains(43));
    }

    /// A preorder of folders whose children are numbered in order (the
    /// leaves of each folder are a run), like a file tree.
    fn folders(next_id: &mut NodeId, n: usize, level: usize, seed: &mut u64) -> Vec<FlatRow> {
        let mut out = Vec::new();
        while out.len() < n {
            let kids = (step(seed) % 40) as usize;
            let size = 1 + (step(seed) % 3) as usize;
            let pos = 1 + (step(seed) % size as u64) as usize;
            out.push(FlatRow {
                id: *next_id,
                level,
                pos,
                size,
                branch: kids > 0,
                loading: false,
            });
            *next_id += 1;
            for k in 0..kids {
                out.push(FlatRow {
                    id: *next_id,
                    level: level + 1,
                    pos: k + 1,
                    size: kids,
                    branch: false,
                    loading: false,
                });
                *next_id += 1;
            }
            if step(seed).is_multiple_of(5) {
                *next_id += 1;
            }
        }
        out
    }

    /// Rows kept as runs give the same answers as a plain list, through
    /// pushes and subtree replacements.
    #[test]
    fn runs_of_siblings_match_a_plain_list() {
        let mut seed = 11u64;
        let mut next = 0;
        let mut model = folders(&mut next, 4000, 1, &mut seed);
        let mut store = RowStore::default();
        for r in &model {
            store.push(*r);
        }
        check(&store, &model);
        let runs = store
            .blocks
            .iter()
            .filter(|b| matches!(b.rows, Rows::Run { .. }))
            .count();
        assert!(
            runs * 2 > store.blocks.len(),
            "{runs} runs of {} blocks",
            store.blocks.len()
        );
        for round in 0..120 {
            let i = step(&mut seed) as usize % model.len().max(1);
            let end = model_end(&model, i);
            let n = if round % 3 == 0 {
                0
            } else {
                step(&mut seed) as usize % 1500
            };
            let fresh = folders(&mut next, n, model[i].level + 1, &mut seed);
            let taken = store.splice(i + 1, end - i - 1, fresh.clone());
            let expected: Vec<FlatRow> = model.splice(i + 1..end, fresh).collect();
            assert_eq!(taken, expected);
            if round % 10 == 0 {
                check(&store, &model);
            }
        }
        check(&store, &model);
        assert_eq!(store.duplicates(), 0);
    }

    /// A run block keeps two rows whatever its length.
    #[test]
    fn a_folder_and_its_leaves_are_two_rows() {
        let mut rows = vec![FlatRow {
            id: 10,
            level: 1,
            pos: 1,
            size: 1,
            branch: true,
            loading: false,
        }];
        rows.extend((0..500).map(|k| FlatRow {
            id: 11 + k as NodeId,
            level: 2,
            pos: k + 1,
            size: 500,
            branch: false,
            loading: false,
        }));
        let compact = Rows::from_vec(rows.clone());
        assert!(matches!(
            compact,
            Rows::Run {
                head: Some(_),
                len: 500,
                ..
            }
        ));
        assert_eq!(compact.iter().collect::<Vec<_>>(), rows);
        let mut pushed = Rows::default();
        for r in &rows {
            assert!(pushed.push(*r));
        }
        assert!(matches!(
            pushed,
            Rows::Run {
                head: Some(_),
                len: 500,
                ..
            }
        ));
    }
}
