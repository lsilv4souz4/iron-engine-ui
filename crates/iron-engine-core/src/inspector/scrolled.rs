//! What scrolling changes for `small-target`: what a scroll area shows, and
//! whether scrolling moves a target clear of what does not scroll with it.

use std::collections::HashMap;

use super::audit::{encloses, overlaps, ROUNDING};
use super::snapshot::{NodeView, Snapshot};
use super::tree_facts::TreeFacts;
use crate::core::accessibility::AccessibleScroll;
use crate::core::interaction::{touch_area, TOUCH_TARGET_DP};
use crate::layout::LayoutRect;

/// Tolerance of the comparisons, in dp.
const SLACK: f32 = 0.01;

/// A scroll area: what it shows, and its position.
pub(super) struct Area {
    shows: LayoutRect,
    scroll: AccessibleScroll,
}

/// The nodes with something to scroll to, by id.
pub(super) fn areas(snapshot: &Snapshot, facts: &TreeFacts) -> HashMap<u64, Area> {
    snapshot
        .nodes
        .iter()
        .filter_map(|n| {
            let scroll = *facts.scroll.get(&n.id)?;
            let b = n.bounds;
            let shows = LayoutRect::new(b.x, b.y, b.width, b.height);
            (scroll.x_max > 0.0 || scroll.y_max > 0.0).then_some((n.id, Area { shows, scroll }))
        })
        .collect()
}

/// A box the touch hit test sees.
pub(super) struct Target<'a> {
    pub(super) node: &'a NodeView,
    /// Position in the tree, parents first.
    pub(super) index: usize,
    pub(super) rect: LayoutRect,
    /// Its touch area is larger than its drawing.
    pub(super) grows: bool,
    /// The nodes it is in, from the inside out.
    pub(super) ancestors: Vec<u64>,
    /// The scroll areas that move it, from the inside out.
    pub(super) areas: Vec<u64>,
}

impl Target<'_> {
    /// The part of it that shows to what is moved by `shared` only: cut by its
    /// other scroll areas, past `except`. `None` when all of it is scrolled
    /// away.
    pub(super) fn shown_outside(
        &self,
        shared: &[u64],
        except: u64,
        areas: &HashMap<u64, Area>,
    ) -> Option<LayoutRect> {
        let mut rect = self.rect;
        let own = self
            .areas
            .iter()
            .filter(|id| **id != except && !shared.contains(id));
        for area in own.filter_map(|id| areas.get(id)) {
            rect = rect.intersect(area.shows);
        }
        (rect.width > 0.0 && rect.height > 0.0).then_some(rect)
    }

    /// What a press can take of the part `shown` of it: the drawing, or the
    /// touch area when it grows.
    pub(super) fn reach(&self, shown: LayoutRect) -> LayoutRect {
        if self.grows {
            touch_area(shown)
        } else {
            shown
        }
    }

    /// A box no press on this target leaves, whatever part of it shows.
    pub(super) fn farthest(&self) -> LayoutRect {
        let margin = if self.grows {
            TOUCH_TARGET_DP * 0.5
        } else {
            0.0
        };
        widened(&self.rect, margin)
    }
}

fn widened(r: &LayoutRect, margin: f32) -> LayoutRect {
    LayoutRect::new(
        r.x - margin,
        r.y - margin,
        r.width + 2.0 * margin,
        r.height + 2.0 * margin,
    )
}

/// The targets near each scroll area that its scrolling does not move, with
/// what a press takes there. Read once for each area.
#[derive(Default)]
pub(super) struct Fixed(HashMap<u64, Vec<(usize, LayoutRect)>>);

impl Fixed {
    fn around(
        &mut self,
        id: u64,
        area: &Area,
        targets: &[Target],
        areas: &HashMap<u64, Area>,
    ) -> &[(usize, LayoutRect)] {
        self.0.entry(id).or_insert_with(|| {
            // Only what is near the area can meet a target it shows. What
            // lies under or over all of it is there at every position.
            let near = widened(&area.shows, TOUCH_TARGET_DP);
            targets
                .iter()
                .enumerate()
                .filter(|(_, t)| t.node.id != id && !t.areas.contains(&id))
                .filter_map(|(at, t)| {
                    let shown = t.shown_outside(&[], id, areas)?;
                    let reach = t.reach(shown);
                    (!encloses(&shown, &area.shows) && overlaps(&reach, &near))
                        .then_some((at, reach))
                })
                .collect()
        })
    }
}

/// Where a side of length `len` at `at` can be scrolled to, wholly inside the
/// `room` (start, length) the area shows: presses outside it are not the
/// target's. An axis that does not scroll keeps its place. `None` when no
/// position shows the whole side.
fn range(at: f32, len: f32, offset: f32, most: f32, room: (f32, f32)) -> Option<(f32, f32)> {
    if most <= 0.0 {
        return Some((at, at));
    }
    let low = (at - (most - offset)).max(room.0);
    let high = (at + offset).min(room.0 + room.1 - len);
    (low <= high + SLACK).then_some((low, high.max(low)))
}

/// Whether a side of length `len` has a place in `room` (first and last start)
/// that meets none of the `taken` sides (start, length).
fn has_room(room: (f32, f32), len: f32, taken: impl Iterator<Item = (f32, f32)>) -> bool {
    // The starts at which the side meets each of them.
    let mut blocked: Vec<(f32, f32)> = taken
        .map(|(start, side)| (start - len + ROUNDING, start + side - ROUNDING))
        .filter(|(from, to)| *to > room.0 && *from < room.1)
        .collect();
    blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut at = room.0;
    for (from, to) in blocked {
        if from >= at {
            break;
        }
        at = at.max(to);
    }
    at <= room.1 + SLACK
}

/// The innermost scroll area of `target` that can move `reach`, what a finger
/// takes for it, to where it meets nothing that stays outside that area.
/// `None` when no area can: the neighbours are there at every position.
/// `meets` tells which of the targets take presses from this one.
pub(super) fn area_that_frees(
    target: &Target,
    reach: LayoutRect,
    targets: &[Target],
    areas: &HashMap<u64, Area>,
    fixed: &mut Fixed,
    meets: impl Fn(&Target) -> bool,
) -> Option<u64> {
    let mut place = reach;
    for id in &target.areas {
        let area = areas.get(id)?;
        let (shows, s) = (area.shows, area.scroll);
        let xs = range(place.x, place.width, s.x, s.x_max, (shows.x, shows.width));
        let ys = range(place.y, place.height, s.y, s.y_max, (shows.y, shows.height));
        let (Some(xs), Some(ys)) = (xs, ys) else {
            continue;
        };
        // The column and the row the target moves along.
        let (x, y) = (place.x.min(xs.1).max(xs.0), place.y.min(ys.1).max(ys.0));
        let column = LayoutRect::new(x, ys.0, place.width, ys.1 - ys.0 + place.height);
        let row = LayoutRect::new(xs.0, y, xs.1 - xs.0 + place.width, place.height);
        let around = fixed.around(*id, area, targets, areas);
        let on_the_way = |way: LayoutRect| {
            around
                .iter()
                .filter(move |(_, r)| overlaps(r, &way))
                .filter(|(at, _)| targets.get(*at).is_some_and(&meets))
                .map(|(_, r)| r)
        };
        if has_room(
            ys,
            place.height,
            on_the_way(column).map(|r| (r.y, r.height)),
        ) || has_room(xs, place.width, on_the_way(row).map(|r| (r.x, r.width)))
        {
            return Some(*id);
        }
        (place.x, place.y) = (x, y);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::has_room;

    /// The places left between other sides, against trying every tenth of a dp.
    #[test]
    fn has_room_finds_every_gap() {
        let cases: [(&[(f32, f32)], bool); 7] = [
            (&[], true),
            (&[(0.0, 200.0)], false),
            (&[(0.0, 52.0)], true),
            (&[(0.0, 53.0)], false),
            (&[(60.0, 100.0), (0.0, 12.0)], true),
            (&[(59.0, 100.0), (0.0, 12.0)], false),
            // Out of order, and one inside another.
            (&[(90.0, 60.0), (0.0, 80.0), (10.0, 5.0)], false),
        ];
        for (taken, free) in cases {
            // A side of 48 that starts between 2 and 52.
            let found = has_room((2.0, 52.0), 48.0, taken.iter().copied());
            let tried = (20..=520).any(|at| {
                let at = at as f32 * 0.1;
                taken
                    .iter()
                    .all(|(s, l)| at + 48.0 <= *s + 0.011 || at >= s + l - 0.011)
            });
            assert_eq!((found, tried), (free, free), "{taken:?}");
        }
        assert!(has_room((5.0, 5.0), 48.0, [(53.0, 9.0)].into_iter()));
        assert!(!has_room((5.0, 5.0), 48.0, [(52.0, 9.0)].into_iter()));
    }
}
