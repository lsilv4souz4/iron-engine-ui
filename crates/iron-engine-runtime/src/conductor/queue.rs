//! Deadline-ordered queue shared by the timer queues, the virtual clock, the
//! `block_on` sleep driver and the pending questions of a distributed node.
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

/// Values ordered by `(deadline, id)`; ids are unique and stable, so an entry
/// can be removed or moved without scanning (`O(log n)` each). Equal
/// deadlines keep insertion order (older ids first).
///
/// Ids come from [`insert`](Self::insert) (fresh, counting from 1) or from
/// the caller through [`insert_with_id`](Self::insert_with_id); a queue
/// should use one of the two schemes, so ids never collide.
#[derive(Debug)]
pub struct DeadlineQueue<V> {
    entries: BTreeMap<(Duration, u64), V>,
    index: HashMap<u64, Duration>,
    next_id: u64,
}

impl<V> Default for DeadlineQueue<V> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            index: HashMap::new(),
            next_id: 1,
        }
    }
}

impl<V> DeadlineQueue<V> {
    /// Inserts with a fresh id and returns it.
    pub fn insert(&mut self, at: Duration, value: V) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.insert_with_id(id, at, value);
        id
    }
    /// Inserts `id` at `at`, or moves it there if it is already queued (the
    /// old value is dropped).
    pub fn insert_with_id(&mut self, id: u64, at: Duration, value: V) {
        if let Some(old) = self.index.insert(id, at) {
            self.entries.remove(&(old, id));
        }
        self.entries.insert((at, id), value);
    }
    /// Removes `id`, returning its value.
    pub fn remove(&mut self, id: u64) -> Option<V> {
        let at = self.index.remove(&id)?;
        self.entries.remove(&(at, id))
    }
    /// Queued entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    /// True when nothing is queued.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// Earliest deadline.
    pub fn next_deadline(&self) -> Option<Duration> {
        self.entries.keys().next().map(|(at, _)| *at)
    }
    /// The earliest entry: deadline, id and value.
    pub fn first(&self) -> Option<(Duration, u64, &V)> {
        self.entries
            .iter()
            .next()
            .map(|((at, id), v)| (*at, *id, v))
    }
    /// Removes and returns the earliest entry (id, deadline, value) if it is
    /// due at `now`.
    pub fn pop_due(&mut self, now: Duration) -> Option<(u64, Duration, V)> {
        let (&(at, id), _) = self.entries.iter().next()?;
        if at > now {
            return None;
        }
        self.index.remove(&id);
        self.entries.remove(&(at, id)).map(|v| (id, at, v))
    }
    /// Entries due at `now`.
    pub fn due_count(&self, now: Duration) -> usize {
        self.entries.range(..=(now, u64::MAX)).count()
    }
    /// Removes the entries matching `dead`, returning them.
    pub fn remove_where(&mut self, dead: impl Fn(&V) -> bool) -> Vec<V> {
        let keys: Vec<(Duration, u64)> = self
            .entries
            .iter()
            .filter(|(_, v)| dead(v))
            .map(|(k, _)| *k)
            .collect();
        keys.into_iter()
            .filter_map(|(at, id)| {
                self.index.remove(&id);
                self.entries.remove(&(at, id))
            })
            .collect()
    }
    /// Removes every entry, returning the values so the caller drops them
    /// outside its lock.
    pub fn drain_all(&mut self) -> Vec<V> {
        self.index.clear();
        std::mem::take(&mut self.entries).into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_by_deadline_then_insertion_and_moves_by_id() {
        let mut q = DeadlineQueue::default();
        assert!(q.is_empty());
        let a = q.insert(Duration::from_millis(20), 'a');
        let b = q.insert(Duration::from_millis(10), 'b');
        let c = q.insert(Duration::from_millis(10), 'c');
        assert_eq!(q.next_deadline(), Some(Duration::from_millis(10)));
        assert_eq!(q.due_count(Duration::from_millis(10)), 2);
        q.insert_with_id(b, Duration::from_millis(30), 'B');
        assert_eq!(q.pop_due(Duration::from_millis(15)).map(|e| e.0), Some(c));
        assert_eq!(q.pop_due(Duration::from_millis(15)), None);
        assert_eq!(q.remove(a), Some('a'));
        assert_eq!(q.len(), 1);
        assert_eq!(q.first().map(|e| *e.2), Some('B'));
        assert_eq!(q.drain_all(), vec!['B']);
        assert_eq!(q.remove(b), None);
    }
}
