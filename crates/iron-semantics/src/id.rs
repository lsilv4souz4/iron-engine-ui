//! Widget identity (the core re-exports it as
//! `iron_engine_core::core::widget::{keyed, WidgetId}`).

use std::sync::atomic::{AtomicU64, Ordering};

/// Unique numeric identifier of each Widget instance.
///
/// Three ranges that never meet: hand-written ids (`WidgetId(n)` with
/// `n < 2^32`, for tests, bindings and fixed nodes), counted ids from
/// [`WidgetId::next`] (from [`WidgetId::FIRST_COUNTED`] up) and ids derived
/// from a key (top bit set). The few fixed system nodes (such as
/// [`ANNOUNCER_NODE_ID`](crate::accessibility::ANNOUNCER_NODE_ID)) sit
/// at the very top of the keyed range, `u64::MAX - n`, where a key hash
/// landing is as unlikely as any other key collision; they are not widgets,
/// so [`WidgetId::is_keyed`] being true for them has no effect. A repeated id inside one tree is still possible
/// (the same key twice, a literal reused): the layout reports it as a
/// `duplicate_widget_id` fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WidgetId(pub u64);

static NEXT_WIDGET_ID: AtomicU64 = AtomicU64::new(WidgetId::FIRST_COUNTED);

iron_thread_store::thread_store! {
    static LOCAL_ALLOCATED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Bit set on every id derived from a key; the global counter never
/// reaches it, so keyed and counted ids never collide.
const KEYED_BIT: u64 = 1 << 63;

iron_thread_store::thread_store! {
    /// Open [`keyed`] scopes, innermost last: (path hash, ids handed out).
    static KEY_SCOPES: std::cell::RefCell<Vec<(u64, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn mix_key(parent: u64, key: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parent.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}

fn hash_key(key: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

/// Keyed reconciliation: builds widgets whose ids are derived from `key`
/// and the enclosing keyed scopes (the parent path) instead of the global
/// counter. Rebuilding the same subtree under the same key and path gives
/// every widget in it (and every internal id it allocates) the same
/// [`WidgetId`] as before, so focus, pointer capture, hover, animations keyed
/// by id and the text caret survive the rebuild.
///
/// Keys must be unique among siblings of the same scope (like React keys);
/// a repeated key under the same path repeats ids. Scopes nest:
///
/// ```
/// use iron_semantics::id::{keyed, WidgetId};
/// let a = keyed("form", || keyed("name", WidgetId::next));
/// let b = keyed("form", || keyed("name", WidgetId::next));
/// assert_eq!(a, b);
/// assert_ne!(a, keyed("other", || keyed("name", WidgetId::next)));
/// ```
pub fn keyed<R>(key: impl std::hash::Hash, build: impl FnOnce() -> R) -> R {
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            KEY_SCOPES.with(|s| {
                s.borrow_mut().pop();
            });
        }
    }
    let key = hash_key(&key);
    KEY_SCOPES.with(|s| {
        let mut scopes = s.borrow_mut();
        let path = mix_key(scopes.last().map_or(0, |(parent, _)| *parent), key);
        scopes.push((path, 0));
    });
    let _pop = Pop;
    build()
}

impl WidgetId {
    /// First id the counter hands out: everything below is left to ids
    /// written by hand, so they never equal a counted one.
    pub const FIRST_COUNTED: u64 = 1 << 32;
    /// Allocates a new widget id: process-unique from the global counter, or
    /// derived from the key path inside a [`keyed`] scope.
    pub fn next() -> Self {
        LOCAL_ALLOCATED.with(|n| n.set(n.get().wrapping_add(1)));
        let keyed = KEY_SCOPES.with(|s| {
            s.borrow_mut().last_mut().map(|(path, count)| {
                let id = mix_key(*path, *count);
                *count = count.wrapping_add(1);
                id
            })
        });
        match keyed {
            Some(id) => Self(id | KEYED_BIT),
            None => Self(NEXT_WIDGET_ID.fetch_add(1, Ordering::Relaxed)),
        }
    }
    /// A stable id from a key alone (for `with_id`). The same key gives
    /// the same id on every call; it never equals a counted id.
    pub fn from_key(key: impl std::hash::Hash) -> Self {
        Self(mix_key(u64::MAX, hash_key(&key)) | KEYED_BIT)
    }
    /// Whether the id was derived from a key ([`keyed`], [`from_key`](Self::from_key)).
    pub fn is_keyed(self) -> bool {
        self.0 & KEYED_BIT != 0
    }
    /// How many ids this thread has handed out so far. It only grows when a
    /// widget is created on the UI thread, so a host can tell "nothing new was
    /// mounted" without walking the tree. Per thread: widgets created
    /// elsewhere never reach this host's tree without a job on its own thread.
    pub fn allocated() -> u64 {
        LOCAL_ALLOCATED.with(std::cell::Cell::get)
    }
}
