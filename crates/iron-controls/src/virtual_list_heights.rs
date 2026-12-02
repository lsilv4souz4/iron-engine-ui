//! The item heights of a variable-height list and their running
//! sums, kept in blocks.
//!
//! A flat array of running sums makes every height correction and every
//! insert rewrite the sums of all the items after it: with 10 million rows a
//! correction near the top cost about 7 ms per frame and an insert 27 ms.
//! Here the items live in blocks of about [`BLOCK`] heights; each block keeps
//! the running sums of its own heights, and the block tops are one short
//! array. Changing a height rewrites the rest of its block and the block tops
//! after it (a few thousand additions), inserting or removing moves only the
//! block it lands in, and every query is two binary searches. The sums are
//! `f64`, exact for every list a screen can show.

/// Target number of heights per block. A block is split when it grows to
/// twice this, so every operation touches at most `2 * BLOCK` heights plus
/// one entry per block.
const BLOCK: usize = 2048;

use std::cell::OnceCell;

#[derive(Debug, Clone, Default)]
struct Block {
    heights: Vec<f32>,
    /// `ends[k]`: sum of `heights[..=k]`, from the block's top. Only for blocks
    /// asked: filled the first time the block is asked (or changed), so building
    /// 10 million rows of differing estimates writes their heights only.
    ends: OnceCell<Vec<f64>>,
    /// Sum of `heights`, in the same order as `ends` (its last entry).
    sum: f64,
    /// `(h, n)`: `n` items all `h` tall, with `heights` and `ends`
    /// empty. A list built from one estimate keeps no array per item until
    /// a height is corrected, and then only that block gets its arrays.
    uniform: Option<(f32, usize)>,
}

impl Block {
    fn from_heights(heights: Vec<f32>) -> Self {
        let mut sum = 0.0;
        for h in &heights {
            sum += f64::from(*h);
        }
        Self {
            ends: OnceCell::new(),
            heights,
            sum,
            uniform: None,
        }
    }

    /// The running sums, computed on first use.
    fn ends(&self) -> &[f64] {
        self.ends.get_or_init(|| {
            let mut sum = 0.0;
            self.heights
                .iter()
                .map(|h| {
                    sum += f64::from(*h);
                    sum
                })
                .collect()
        })
    }

    fn len(&self) -> usize {
        match self.uniform {
            Some((_, n)) => n,
            None => self.heights.len(),
        }
    }

    fn height(&self, k: usize) -> Option<f32> {
        match self.uniform {
            Some((h, n)) => (k < n).then_some(h),
            None => self.heights.get(k).copied(),
        }
    }

    /// The per-item arrays of a uniform block, before it changes.
    fn materialize(&mut self) {
        if let Some((h, n)) = self.uniform.take() {
            self.heights = vec![h; n];
            self.sum_from(0);
        }
    }

    /// Items of this block whose end is at or above `local` (from the top
    /// of the block): the same count as a search over `ends`.
    fn ends_at_or_above(&self, local: f64) -> usize {
        let Some((h, n)) = self.uniform else {
            return self.ends().partition_point(|e| *e <= local);
        };
        let h = f64::from(h);
        // `(j + 1) * h` is the end of item `j`, exactly what the running
        // sum gives (one f32 times a block count fits an f64).
        let mut k = if h > 0.0 {
            ((local / h).floor().max(0.0) as usize).min(n)
        } else if local >= 0.0 {
            n
        } else {
            0
        };
        while k > 0 && k as f64 * h > local {
            k -= 1;
        }
        while k < n && (k + 1) as f64 * h <= local {
            k += 1;
        }
        k
    }

    /// Recomputes the running sums from item `k` on (the heights before it
    /// are unchanged); sums never computed are computed whole.
    fn sum_from(&mut self, k: usize) {
        let k = if self.ends.get().is_some() {
            k
        } else {
            // Never computed: an empty cell takes the whole sums below.
            let _ = self.ends.set(Vec::new());
            0
        };
        let Some(ends) = self.ends.get_mut() else {
            return;
        };
        ends.resize(self.heights.len(), 0.0);
        let mut sum = match k.checked_sub(1) {
            Some(before) => ends.get(before).copied().unwrap_or(0.0),
            None => 0.0,
        };
        for (end, h) in ends.iter_mut().zip(&self.heights).skip(k) {
            sum += f64::from(*h);
            *end = sum;
        }
        self.sum = ends.last().copied().unwrap_or(0.0);
    }

    fn total(&self) -> f64 {
        match self.uniform {
            Some((h, n)) => n as f64 * f64::from(h),
            None => self.sum,
        }
    }

    /// Top of item `k` of this block, from the block's top.
    fn top(&self, k: usize) -> f64 {
        if let Some((h, n)) = self.uniform {
            return k.min(n) as f64 * f64::from(h);
        }
        match k.checked_sub(1) {
            Some(before) => self
                .ends()
                .get(before)
                .copied()
                .unwrap_or_else(|| self.total()),
            None => 0.0,
        }
    }
}

/// Heights of `len` items and the top of each, for the variable-height mode
/// of [`VirtualList`](super::VirtualList).
#[derive(Debug, Clone, Default)]
pub(crate) struct HeightIndex {
    blocks: Vec<Block>,
    /// Index of the first item of each block.
    starts: Vec<usize>,
    /// Top of each block in content space.
    tops: Vec<f64>,
    len: usize,
}

impl HeightIndex {
    /// The heights `height(0)`, ..., `height(len - 1)`.
    pub(crate) fn from_fn(len: usize, mut height: impl FnMut(usize) -> f32) -> Self {
        Self::from_blocks(len, |start, out| {
            for (k, h) in out.iter_mut().enumerate() {
                *h = height(start + k);
            }
        })
    }

    /// The heights asked a block of items at a time:
    /// `fill(start, out)` writes those of `start..start + out.len()` (one
    /// call per block instead of one per item).
    pub(crate) fn from_blocks(len: usize, mut fill: impl FnMut(usize, &mut [f32])) -> Self {
        let mut index = Self::default();
        let mut scratch = vec![0.0_f32; BLOCK.min(len)];
        let mut start = 0;
        while start < len {
            let end = (start + BLOCK).min(len);
            let Some(out) = scratch.get_mut(..end - start) else {
                break;
            };
            fill(start, out);
            let first = out.first().copied().unwrap_or(0.0);
            // While every height equals the first, nothing is
            // stored per item.
            let block = if out.iter().all(|h| h.to_bits() == first.to_bits()) {
                Block {
                    uniform: Some((first, end - start)),
                    ..Block::default()
                }
            } else {
                Block::from_heights(out.to_vec())
            };
            index.blocks.push(block);
            start = end;
        }
        index.len = len;
        index.restart_from(0);
        index
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Block of item `i` (`i < len`) and its position in that block.
    fn locate(&self, i: usize) -> Option<(usize, usize)> {
        if i >= self.len {
            return None;
        }
        let b = self.starts.partition_point(|s| *s <= i).checked_sub(1)?;
        Some((b, i - self.starts.get(b)?))
    }

    /// Height of item `i` (0 past the end).
    pub(crate) fn height(&self, i: usize) -> f32 {
        self.locate(i)
            .and_then(|(b, k)| self.blocks.get(b)?.height(k))
            .unwrap_or(0.0)
    }

    /// Top of item `i`; `offset(len)` is the total, and so is any `i` past it.
    pub(crate) fn offset(&self, i: usize) -> f64 {
        match self.locate(i) {
            Some((b, k)) => {
                self.tops.get(b).copied().unwrap_or(0.0)
                    + self.blocks.get(b).map_or(0.0, |block| block.top(k))
            }
            None => self.total(),
        }
    }

    pub(crate) fn total(&self) -> f64 {
        match (self.tops.last(), self.blocks.last()) {
            (Some(top), Some(block)) => top + block.total(),
            _ => 0.0,
        }
    }

    /// The number of items whose top is at or above `y`, minus one: the item
    /// that contains `y` (`len` when `y` is past the end, 0 when empty).
    /// The same answer as a binary search over the `len + 1` running sums.
    pub(crate) fn index_at(&self, y: f64) -> usize {
        // Blocks whose top is at or above `y`: the item is in the last one.
        let Some(b) = self.tops.partition_point(|t| *t <= y).checked_sub(1) else {
            return 0;
        };
        let (Some(block), Some(top), Some(start)) =
            (self.blocks.get(b), self.tops.get(b), self.starts.get(b))
        else {
            return 0;
        };
        let local = y - top;
        // Items of the block whose end is at or above `local` end before
        // `y`: the item containing `y` is the next one.
        let k = block.ends_at_or_above(local);
        start + k
    }

    /// Sets the height of item `i`. Returns whether it changed.
    pub(crate) fn set(&mut self, i: usize, h: f32) -> bool {
        let Some((b, k)) = self.locate(i) else {
            return false;
        };
        let Some(block) = self.blocks.get_mut(b) else {
            return false;
        };
        if block.height(k) == Some(h) {
            return false;
        }
        block.materialize();
        match block.heights.get_mut(k) {
            Some(slot) if *slot != h => *slot = h,
            _ => return false,
        }
        block.sum_from(k);
        self.restart_tops_from(b);
        true
    }

    /// Inserts `heights` before item `at` (at the end when `at >= len`).
    pub(crate) fn insert(&mut self, at: usize, heights: Vec<f32>) {
        if heights.is_empty() {
            return;
        }
        let count = heights.len();
        if self.blocks.is_empty() {
            *self = Self::from_fn(count, |i| heights.get(i).copied().unwrap_or(0.0));
            return;
        }
        let (b, k) = match self.locate(at) {
            Some(found) => found,
            None => {
                let last = self.blocks.len() - 1;
                (last, self.blocks.get(last).map_or(0, Block::len))
            }
        };
        let Some(block) = self.blocks.get_mut(b) else {
            return;
        };
        block.materialize();
        block.heights.splice(k..k, heights);
        block.sum_from(k);
        self.len += count;
        if block.heights.len() >= 2 * BLOCK {
            let whole = std::mem::take(&mut block.heights);
            let pieces: Vec<Block> = whole
                .chunks(BLOCK)
                .map(|chunk| Block::from_heights(chunk.to_vec()))
                .collect();
            self.blocks.splice(b..=b, pieces);
        }
        self.restart_from(b);
    }

    /// Removes the items `start..end` (clamped to the list).
    pub(crate) fn remove(&mut self, start: usize, end: usize) {
        let end = end.min(self.len);
        if start >= end {
            return;
        }
        // Remove from the last block back, so earlier positions hold.
        let mut i = end;
        let mut first_block = self.blocks.len();
        while i > start {
            let Some((b, k_end)) = self.locate(i - 1).map(|(b, k)| (b, k + 1)) else {
                break;
            };
            let block_start = self.starts.get(b).copied().unwrap_or(0);
            let k_start = start.saturating_sub(block_start);
            if let Some(block) = self.blocks.get_mut(b) {
                block.materialize();
                block.heights.drain(k_start..k_end);
                block.sum_from(k_start);
            }
            first_block = b;
            i = block_start.max(start);
            // `locate` reads the starts of the blocks before `b`, still exact.
        }
        self.len -= end - start;
        self.blocks.retain(|block| block.len() > 0);
        self.restart_from(first_block.min(self.blocks.len()));
    }

    /// Moves item `from` to position `to` (its position after the move).
    pub(crate) fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.len || to >= self.len || from == to {
            return;
        }
        let h = self.height(from);
        self.remove(from, from + 1);
        self.insert(to, vec![h]);
    }

    /// Heights kept one by one (the items of non-uniform blocks).
    #[cfg(test)]
    fn stored_items(&self) -> usize {
        self.blocks.iter().map(|b| b.heights.len()).sum()
    }

    /// Running sums computed so far (only for blocks asked).
    #[cfg(test)]
    fn stored_sums(&self) -> usize {
        self.blocks
            .iter()
            .map(|b| b.ends.get().map_or(0, Vec::len))
            .sum()
    }

    /// Recomputes the block starts and tops from block `b` on.
    fn restart_from(&mut self, b: usize) {
        self.starts.truncate(b);
        let mut start = match b.checked_sub(1) {
            Some(before) => {
                self.starts.get(before).copied().unwrap_or(0)
                    + self.blocks.get(before).map_or(0, Block::len)
            }
            None => 0,
        };
        for block in self.blocks.iter().skip(b) {
            self.starts.push(start);
            start += block.len();
        }
        self.tops.truncate(b);
        self.tops.resize(self.blocks.len(), 0.0);
        self.restart_tops_from(b);
    }

    /// Recomputes the block tops after block `b` (block `b`'s total changed).
    fn restart_tops_from(&mut self, b: usize) {
        let mut top = match b.checked_sub(1) {
            Some(before) => {
                self.tops.get(before).copied().unwrap_or(0.0)
                    + self.blocks.get(before).map_or(0.0, Block::total)
            }
            None => 0.0,
        };
        for (slot, block) in self.tops.iter_mut().zip(&self.blocks).skip(b) {
            *slot = top;
            top += block.total();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// The plain running sums the index must agree with.
    fn sums(heights: &[f32]) -> Vec<f64> {
        let mut out = vec![0.0];
        let mut sum = 0.0;
        for h in heights {
            sum += f64::from(*h);
            out.push(sum);
        }
        out
    }

    fn check(index: &HeightIndex, model: &[f32]) {
        assert_eq!(index.len(), model.len());
        let prefix = sums(model);
        for (i, top) in prefix.iter().enumerate() {
            assert_eq!(index.offset(i), *top, "offset({i})");
        }
        for (i, h) in model.iter().enumerate() {
            assert_eq!(index.height(i), *h, "height({i})");
        }
        assert_eq!(index.total(), *prefix.last().unwrap());
        // index_at agrees with the binary search over the running sums at
        // every top, just before it and in the middle of each item.
        for (i, top) in prefix.iter().enumerate() {
            for y in [*top - 0.25, *top, *top + 0.25] {
                let want = prefix.partition_point(|p| *p <= y).saturating_sub(1);
                assert_eq!(index.index_at(y), want, "index_at({y}) near item {i}");
            }
        }
    }

    /// A small deterministic generator, so the test needs no crate.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    #[test]
    fn every_operation_agrees_with_plain_running_sums() {
        // Across several block boundaries.
        let len = 3 * BLOCK + 17;
        run_operations((0..len).map(|i| (i % 7) as f32 * 8.0 + 20.0).collect(), 71);
    }

    /// Lists built from one estimate (whole blocks with no per-item
    /// arrays), with a fraction that is not a round number, with zero
    /// heights, and uniform blocks next to mixed ones.
    #[test]
    fn uniform_blocks_agree_with_plain_running_sums() {
        let len = 3 * BLOCK + 17;
        run_operations(vec![52.0; len], 72);
        run_operations(vec![33.3; len], 73);
        run_operations(vec![0.0; len], 74);
        let mixed: Vec<f32> = (0..len)
            .map(|i| {
                if i < 2 * BLOCK {
                    48.0
                } else {
                    (i % 3) as f32 + 0.25
                }
            })
            .collect();
        run_operations(mixed, 75);
    }

    /// Built from one estimate, the index keeps no height per item;
    /// a correction gives arrays to its block only.
    #[test]
    fn a_list_built_from_one_estimate_stores_no_height_per_item() {
        let mut index = HeightIndex::from_fn(10 * BLOCK, |_| 52.0);
        assert_eq!(index.stored_items(), 0);
        assert!(index.set(3 * BLOCK + 1, 80.0));
        assert_eq!(index.stored_items(), BLOCK);
        assert!(!index.set(5, 52.0), "the same height is no change");
        assert_eq!(index.stored_items(), BLOCK);
        assert_eq!(index.offset(10 * BLOCK), 10.0 * BLOCK as f64 * 52.0 + 28.0);
    }

    /// A list of differing estimates stores their heights but no
    /// running sum until a block is asked or changed, and a block changed
    /// before it was ever asked still agrees with the plain running sums.
    #[test]
    fn running_sums_are_computed_only_for_the_blocks_asked() {
        let model: Vec<f32> = (0..10 * BLOCK)
            .map(|i| 40.0 + (i % 3) as f32 * 10.0)
            .collect();
        let mut index = HeightIndex::from_fn(model.len(), |i| model[i]);
        assert_eq!(index.stored_items(), model.len());
        assert_eq!(index.stored_sums(), 0);
        assert_eq!(index.total(), *sums(&model).last().unwrap());
        assert_eq!(index.offset(3 * BLOCK + 5), sums(&model)[3 * BLOCK + 5]);
        assert_eq!(index.stored_sums(), BLOCK);
        let mut model = model;
        // Block 6 was never asked: changing it computes its sums whole.
        model[6 * BLOCK + 9] = 7.5;
        assert!(index.set(6 * BLOCK + 9, 7.5));
        model.insert(8 * BLOCK + 1, 33.0);
        index.insert(8 * BLOCK + 1, vec![33.0]);
        model.drain(9 * BLOCK..9 * BLOCK + 4);
        index.remove(9 * BLOCK, 9 * BLOCK + 4);
        check(&index, &model);
    }

    fn run_operations(mut model: Vec<f32>, seed: u64) {
        let mut rng = Lcg(seed);
        let mut index = HeightIndex::from_fn(model.len(), |i| model[i]);
        check(&index, &model);
        for step in 0..400 {
            match rng.below(4) {
                0 => {
                    let i = rng.below(model.len());
                    let h = rng.below(120) as f32 + 0.5;
                    let changed = model[i] != h;
                    model[i] = h;
                    assert_eq!(index.set(i, h), changed);
                }
                1 => {
                    let at = rng.below(model.len() + 1);
                    let count = if step % 50 == 0 {
                        2 * BLOCK
                    } else {
                        rng.below(5) + 1
                    };
                    let new: Vec<f32> = (0..count).map(|k| (k % 5) as f32 * 3.0 + 10.0).collect();
                    model.splice(at..at, new.clone());
                    index.insert(at, new);
                }
                2 => {
                    let start = rng.below(model.len());
                    let count = if step % 60 == 0 {
                        BLOCK + 3
                    } else {
                        rng.below(6) + 1
                    };
                    let end = (start + count).min(model.len());
                    model.drain(start..end);
                    index.remove(start, end);
                }
                _ => {
                    if model.len() > 1 {
                        let from = rng.below(model.len());
                        let to = rng.below(model.len());
                        let h = model.remove(from);
                        model.insert(to, h);
                        index.move_item(from, to);
                    }
                }
            }
            if step % 40 == 0 {
                check(&index, &model);
            }
        }
        check(&index, &model);
    }

    #[test]
    fn empty_and_single_item_lists() {
        let mut index = HeightIndex::from_fn(0, |_| 1.0);
        check(&index, &[]);
        assert_eq!(index.index_at(10.0), 0);
        index.insert(0, vec![30.0]);
        check(&index, &[30.0]);
        index.remove(0, 1);
        check(&index, &[]);
    }
}
