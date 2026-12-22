//! Hasher for maps keyed by ids this process hands out (shared by
//! several modules).
//!
//! A widget id is a counter, and a tree node id is a number the app's
//! provider chose: both need a multiply and a fold, not the cryptographic
//! mixing of the default hasher. That mixing was most of the cost of a
//! frame in which only a hover changed (the paint cache looks up two maps
//! per widget), and of listing a tree of 10 million open rows (a map look up
//! per row). The keys are never input an outsider chooses to collide.

use std::hash::{BuildHasherDefault, Hasher};

/// The hasher; see the module documentation.
#[derive(Default, Clone, Copy, Debug)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(byte)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

/// What a `HashMap` or `HashSet` takes to use [`IdHasher`]
/// (`HashMap::default()` builds one).
pub type IdBuildHasher = BuildHasherDefault<IdHasher>;

/// A key of a list of ids in its order: it changes when one is added, taken
/// out, replaced or moved. The key of a list of children, taken several times
/// a frame, so it costs a multiply per id.
pub(crate) fn sequence_key(ids: impl Iterator<Item = u64>) -> u64 {
    let mut key = 0xCBF2_9CE4_8422_2325_u64;
    let mut count = 0_u64;
    for id in ids {
        key = (key.rotate_left(5) ^ id).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        key ^= key >> 32;
        count += 1;
    }
    (key ^ count).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// Every edit of a list of neighboring ids gives another key.
    #[test]
    fn the_key_of_a_list_sees_every_edit() {
        let ids: Vec<u64> = (5_000..5_200).collect();
        let key = |ids: &[u64]| sequence_key(ids.iter().copied());
        let mut seen = std::collections::HashSet::from([key(&ids)]);
        for at in 0..ids.len() {
            let mut edited = ids.clone();
            edited.remove(at);
            assert!(seen.insert(key(&edited)), "removed {at}");
            edited.insert(at, 9_999);
            assert!(seen.insert(key(&edited)), "replaced {at}");
            for other in at + 1..ids.len() {
                let mut edited = ids.clone();
                edited.swap(at, other);
                assert!(seen.insert(key(&edited)), "swapped {at} and {other}");
            }
        }
        assert_ne!(key(&[]), key(&[0]));
    }

    use crate::core::widget::WidgetId;
    use std::collections::HashMap;
    use std::hash::BuildHasher;

    fn worst_bucket(keys: impl Iterator<Item = u64>) -> u32 {
        let build = IdBuildHasher::default();
        let buckets = 1024usize;
        let mut count = vec![0u32; buckets];
        for key in keys {
            let hash = build.hash_one(WidgetId(key));
            count[(hash as usize) & (buckets - 1)] += 1;
        }
        count.iter().copied().max().unwrap_or(0)
    }

    /// Ids are a counter: consecutive ones must not pile into a few buckets
    /// of a table whose size is a power of two.
    #[test]
    fn consecutive_ids_spread_over_a_power_of_two_table() {
        // 8 per bucket on average.
        let worst = worst_bucket((0..8192u64).map(|id| 1_000_000 + id));
        assert!(worst <= 24, "worst bucket holds {worst}");
    }

    /// Ids with the low bits all zero (written by hand, or a high part and a
    /// counter) must not all land in one bucket either.
    #[test]
    fn ids_with_zero_low_bits_still_spread() {
        let worst = worst_bucket((0..8192u64).map(|id| id << 12));
        assert!(worst <= 24, "worst bucket holds {worst}");
    }

    /// Tree node ids a provider computes, such as folder `f` at
    /// `f * 10_000`, spread too.
    #[test]
    fn ids_on_a_decimal_stride_spread() {
        let worst = worst_bucket((0..8192u64).map(|id| id * 10_000));
        assert!(worst <= 24, "worst bucket holds {worst}");
    }

    #[test]
    fn the_map_keeps_what_it_is_given() {
        let mut map: HashMap<WidgetId, u32, IdBuildHasher> = HashMap::default();
        for id in 0..1000u64 {
            map.insert(WidgetId(id), id as u32);
        }
        assert_eq!(map.len(), 1000);
        assert_eq!(map.get(&WidgetId(417)), Some(&417));
        assert_eq!(map.remove(&WidgetId(417)), Some(417));
        assert_eq!(map.get(&WidgetId(417)), None);
    }
}
