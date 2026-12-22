//! The order in which a pass claims its retained nodes.
//!
//! A pass hands each node request the node of the previous pass that comes
//! next, so a tree that did not change finds every node where it left it.
//! The order is a linked list rather than an array: a container can take the
//! nodes of one child, wherever they are, and put them where that child is
//! laid out now ([`SlotOrder::bring`]), without moving anything else. Removing
//! a row of a long list then leaves the nodes of the rows after it theirs,
//! where in an array every one of them would have slid into its neighbour's.

/// The end of the list, which is also where it starts.
const HEAD: u32 = 0;

#[derive(Debug, Clone, Copy)]
struct Link {
    prev: u32,
    next: u32,
}

/// See the module. Entries are numbers that stay the same while they live.
#[derive(Debug)]
pub(super) struct SlotOrder {
    links: Vec<Link>,
    free: Vec<u32>,
    /// The entry the next claim gets; [`HEAD`] when none is left.
    cursor: u32,
}

impl Default for SlotOrder {
    fn default() -> Self {
        let head = Link {
            prev: HEAD,
            next: HEAD,
        };
        Self {
            links: vec![head],
            free: Vec::new(),
            cursor: HEAD,
        }
    }
}

impl SlotOrder {
    fn link(&self, at: u32) -> Link {
        self.links.get(at as usize).copied().unwrap_or(Link {
            prev: HEAD,
            next: HEAD,
        })
    }

    fn join(&mut self, a: u32, b: u32) {
        if let Some(link) = self.links.get_mut(a as usize) {
            link.next = b;
        }
        if let Some(link) = self.links.get_mut(b as usize) {
            link.prev = a;
        }
    }

    /// Back to the first entry, for a new pass.
    pub(super) fn rewind(&mut self) {
        self.cursor = self.link(HEAD).next;
    }

    pub(super) fn cursor(&self) -> u32 {
        self.cursor
    }

    /// Passes over the entry at the cursor, which was claimed.
    pub(super) fn advance(&mut self) {
        self.cursor = self.link(self.cursor).next;
    }

    /// A new entry right before the cursor, already passed.
    pub(super) fn insert(&mut self) -> u32 {
        let at = self.free.pop().unwrap_or_else(|| {
            self.links.push(Link {
                prev: HEAD,
                next: HEAD,
            });
            (self.links.len() - 1) as u32
        });
        self.join(self.link(self.cursor).prev, at);
        self.join(at, self.cursor);
        at
    }

    fn unlink(&mut self, first: u32, last: u32) {
        self.join(self.link(first).prev, self.link(last).next);
    }

    /// Moves `first..=last` so that `first` is at the cursor. They must be
    /// entries the pass has not reached yet.
    pub(super) fn bring(&mut self, first: u32, last: u32) {
        if first == self.cursor {
            return;
        }
        self.unlink(first, last);
        self.join(self.link(self.cursor).prev, first);
        self.join(last, self.cursor);
        self.cursor = first;
    }

    /// Passes over `first..=last`, which starts at the cursor.
    pub(super) fn pass(&mut self, last: u32) {
        self.cursor = self.link(last).next;
    }

    /// Puts `first..=last` last: whoever claims without a place of its own
    /// may still take them, and what is left there is released.
    pub(super) fn retire(&mut self, first: u32, last: u32) {
        if self.link(last).next == HEAD {
            return;
        }
        if self.cursor == first {
            self.cursor = self.link(last).next;
        }
        self.unlink(first, last);
        self.join(self.link(HEAD).prev, first);
        self.join(last, HEAD);
        if self.cursor == HEAD {
            self.cursor = first;
        }
    }

    /// Closes the entries a child may claim after `last` (or before the
    /// cursor, so that it claims none) and returns the fence put there.
    pub(super) fn fence(&mut self, last: Option<u32>) -> u32 {
        let keep = self.cursor;
        if let Some(last) = last {
            self.cursor = self.link(last).next;
        }
        let fence = self.insert();
        self.cursor = if last.is_some() { keep } else { fence };
        fence
    }

    /// Takes a [`fence`](Self::fence) away; what the child left unclaimed
    /// before it is retired.
    pub(super) fn open(&mut self, fence: u32) {
        let (from, to) = (self.cursor, self.link(fence).prev);
        self.cursor = self.link(fence).next;
        self.unlink(fence, fence);
        self.free.push(fence);
        if from != fence {
            if self.cursor == HEAD {
                self.cursor = from;
            } else {
                self.retire(from, to);
            }
        }
    }

    /// Drops the entry at the cursor; `None` when none is left.
    pub(super) fn release(&mut self) -> Option<u32> {
        let at = self.cursor;
        if at == HEAD {
            return None;
        }
        self.cursor = self.link(at).next;
        self.unlink(at, at);
        self.free.push(at);
        Some(at)
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn walk(order: &SlotOrder) -> Vec<u32> {
        let mut all = Vec::new();
        let mut at = order.link(HEAD).next;
        while at != HEAD {
            assert_eq!(order.link(order.link(at).prev).next, at, "both ways");
            all.push(at);
            at = order.link(at).next;
        }
        all
    }

    fn six() -> SlotOrder {
        let mut order = SlotOrder::default();
        for _ in 0..6 {
            order.insert();
        }
        order.rewind();
        order
    }

    #[test]
    fn a_group_is_brought_to_the_cursor_and_the_rest_keeps_its_order() {
        let mut order = six();
        order.advance();
        order.bring(4, 5);
        assert_eq!(walk(&order), [1, 4, 5, 2, 3, 6]);
        assert_eq!(order.cursor(), 4);
        order.pass(5);
        assert_eq!(order.cursor(), 2);
    }

    #[test]
    fn a_fence_keeps_the_claims_of_a_child_out_of_its_neighbours() {
        let mut order = six();
        // The child had 1 and 2, and now claims three.
        let fence = order.fence(Some(2));
        order.advance();
        order.advance();
        assert_eq!(order.cursor(), fence, "its own are used up");
        let new = order.insert();
        order.open(fence);
        assert_eq!(walk(&order), [1, 2, new, 3, 4, 5, 6]);
        assert_eq!(order.cursor(), 3);
        // A child with nothing of its own claims only new ones.
        let fence = order.fence(None);
        assert_eq!(order.cursor(), fence);
        order.open(fence);
        assert_eq!(order.cursor(), 3);
    }

    #[test]
    fn what_a_child_leaves_goes_last_and_is_released() {
        let mut order = six();
        let fence = order.fence(Some(3));
        order.advance();
        order.open(fence);
        assert_eq!(walk(&order), [1, 4, 5, 6, 2, 3]);
        order.pass(6);
        assert_eq!((order.release(), order.release()), (Some(2), Some(3)));
        assert_eq!(order.release(), None);
        // At the very end there is nowhere further to go.
        order.rewind();
        let fence = order.fence(Some(6));
        order.advance();
        order.open(fence);
        assert_eq!((walk(&order), order.cursor()), (vec![1, 4, 5, 6], 4));
    }
}
