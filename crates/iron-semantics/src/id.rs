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
    ///
    /// With the `inspector` feature the id also remembers where it was
    /// asked for ([`origin`](Self::origin)): the widget constructors of the
    /// component crates pass their caller through, so that is the line of
    /// the app that built the widget.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn next() -> Self {
        LOCAL_ALLOCATED.with(|n| n.set(n.get().wrapping_add(1)));
        let keyed = KEY_SCOPES.with(|s| {
            s.borrow_mut().last_mut().map(|(path, count)| {
                let id = mix_key(*path, *count);
                *count = count.wrapping_add(1);
                id
            })
        });
        let id = match keyed {
            Some(id) => Self(id | KEYED_BIT),
            None => Self(NEXT_WIDGET_ID.fetch_add(1, Ordering::Relaxed)),
        };
        #[cfg(feature = "inspector")]
        origins::note(id, std::panic::Location::caller());
        id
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

    /// The line of code that created the widget with this id, on the thread
    /// that created it: the app's line when the constructor passes its caller
    /// through, else the library line that asked for the id. `None` without
    /// the `inspector` feature, for ids written by hand or derived with
    /// [`from_key`](Self::from_key), and for ids forgotten by
    /// [`keep_widget_origins`].
    pub fn origin(self) -> Option<&'static std::panic::Location<'static>> {
        #[cfg(feature = "inspector")]
        {
            origins::get(self)
        }
        #[cfg(not(feature = "inspector"))]
        {
            None
        }
    }
}

/// Forgets the origin of ids that are not live any more, so the book stays
/// in proportion to the widgets on screen. `live` says whether an id is in
/// use (a host passes its layout boxes); `live_count` is how many are.
/// Cheap when there is nothing to do: the book is only walked once it holds
/// more than twice the live ids plus a margin, and ids created since the last
/// walk are kept whatever `live` says (a widget built but not laid out yet).
/// A no-op without the `inspector` feature.
pub fn keep_widget_origins(live_count: usize, live: impl Fn(WidgetId) -> bool) {
    #[cfg(feature = "inspector")]
    origins::keep(live_count, live);
    #[cfg(not(feature = "inspector"))]
    let _ = (live_count, live);
}

/// How many widget origins this thread remembers (0 without the
/// `inspector` feature).
pub fn widget_origins_kept() -> usize {
    #[cfg(feature = "inspector")]
    {
        origins::len()
    }
    #[cfg(not(feature = "inspector"))]
    {
        0
    }
}

#[cfg(feature = "inspector")]
mod origins {
    use super::WidgetId;
    use std::collections::HashMap;
    use std::panic::Location;

    /// Ids kept above the live count before the book is walked.
    const MARGIN: usize = 4096;

    /// Ids are spread by the counter or by the key hash already: one
    /// multiply mixes them enough, at a fraction of the default hasher's cost.
    #[derive(Default)]
    struct IdHasher(u64);

    impl std::hash::Hasher for IdHasher {
        fn finish(&self) -> u64 {
            self.0
        }
        fn write(&mut self, bytes: &[u8]) {
            for &b in bytes {
                self.0 = (self.0.rotate_left(8) ^ u64::from(b)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            }
        }
        fn write_u64(&mut self, id: u64) {
            self.0 = (id ^ (id >> 29)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    type Ids<V> = HashMap<u64, V, std::hash::BuildHasherDefault<IdHasher>>;

    #[derive(Default)]
    struct Book {
        /// Id → (where it was created, the walk it was created after).
        at: Ids<(&'static Location<'static>, u64)>,
        /// Walks done so far.
        walks: u64,
    }

    iron_thread_store::thread_store! {
        static BOOK: std::cell::RefCell<Option<Book>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn note(id: WidgetId, at: &'static Location<'static>) {
        let _ = BOOK.try_with(|book| {
            let mut book = book.borrow_mut();
            let book = book.get_or_insert_with(Book::default);
            let walk = book.walks;
            book.at.insert(id.0, (at, walk));
        });
    }

    pub(super) fn get(id: WidgetId) -> Option<&'static Location<'static>> {
        BOOK.try_with(|book| {
            book.borrow()
                .as_ref()
                .and_then(|book| book.at.get(&id.0).map(|(at, _)| *at))
        })
        .ok()
        .flatten()
    }

    pub(super) fn keep(live_count: usize, live: impl Fn(WidgetId) -> bool) {
        let _ = BOOK.try_with(|book| {
            let mut book = book.borrow_mut();
            let Some(book) = book.as_mut() else {
                return;
            };
            if book.at.len() <= live_count.saturating_mul(2).saturating_add(MARGIN) {
                return;
            }
            let walk = book.walks;
            book.at
                .retain(|id, (_, created)| *created == walk || live(WidgetId(*id)));
            book.walks = walk.wrapping_add(1);
        });
    }

    pub(super) fn len() -> usize {
        BOOK.try_with(|book| book.borrow().as_ref().map_or(0, |book| book.at.len()))
            .unwrap_or(0)
    }
}

#[cfg(all(test, feature = "inspector"))]
mod origin_tests {
    use super::*;

    /// The id remembers the line that asked for it.
    #[test]
    fn an_id_remembers_where_it_was_made() {
        let id = WidgetId::next();
        let line = line!() - 1;
        let at = id.origin();
        assert_eq!(at.map(|at| at.line()), Some(line));
        assert!(at.is_some_and(|at| at.file().ends_with("id.rs")), "{at:?}");
        assert_eq!(WidgetId(7).origin(), None, "an id written by hand has none");
    }

    /// The book forgets ids no window lays out once it outgrows them, but
    /// never the ones made since its last walk.
    #[test]
    fn the_book_keeps_the_live_ids_and_forgets_the_rest() {
        let live = WidgetId::next();
        let gone: Vec<WidgetId> = (0..5000).map(|_| WidgetId::next()).collect();
        // Nothing walked yet: the ids made since the last walk all stay.
        keep_widget_origins(1, |id| id == live);
        assert!(gone.iter().all(|id| id.origin().is_some()));
        // A new one made now, then a second walk.
        let young = WidgetId::next();
        let more: Vec<WidgetId> = (0..5000).map(|_| WidgetId::next()).collect();
        keep_widget_origins(1, |id| id == live);
        assert!(live.origin().is_some(), "a live id keeps its origin");
        assert!(gone.iter().all(|id| id.origin().is_none()));
        assert!(young.origin().is_some() && more.iter().all(|id| id.origin().is_some()));
        assert!(
            widget_origins_kept() <= 5002 + 1,
            "{}",
            widget_origins_kept()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_ids_are_new_each_time_and_leave_room_for_hand_written_ones() {
        let (a, b) = (WidgetId::next(), WidgetId::next());
        assert!(a.0 >= 4_294_967_296, "{a:?}");
        assert!(b.0 > a.0, "{a:?} {b:?}");
        assert!(!a.is_keyed() && !b.is_keyed());
    }

    #[test]
    fn a_keyed_scope_repeats_its_ids_and_ends_with_the_call() {
        let build = || keyed("form", || [WidgetId::next(), WidgetId::next()]);
        let [first, second] = build();
        assert_ne!(first, second);
        assert!(first.is_keyed() && second.is_keyed());
        assert_eq!(build(), [first, second]);
        assert_ne!(keyed("other", WidgetId::next), first);
        assert!(!WidgetId::next().is_keyed(), "the scope is closed");
    }

    #[test]
    fn a_nested_scope_depends_on_the_scopes_around_it() {
        let name = || keyed("name", WidgetId::next);
        let in_form = keyed("form", name);
        assert_eq!(keyed("form", name), in_form);
        assert_ne!(keyed("list", name), in_form);
        assert_ne!(name(), in_form);
    }

    #[test]
    fn an_id_from_a_key_is_stable_and_marked_as_keyed() {
        let id = WidgetId::from_key("save");
        assert_eq!(WidgetId::from_key("save"), id);
        assert_ne!(WidgetId::from_key("open"), id);
        assert!(id.is_keyed());
        assert!(!WidgetId(7).is_keyed());
    }

    #[test]
    fn a_thread_counts_the_ids_it_hands_out() {
        let before = WidgetId::allocated();
        WidgetId::next();
        keyed("counted", || (WidgetId::next(), WidgetId::next()));
        // A key alone hands nothing out.
        WidgetId::from_key("free");
        assert_eq!(WidgetId::allocated() - before, 3);
    }

    #[cfg(not(feature = "inspector"))]
    #[test]
    fn without_the_inspector_no_origin_is_kept() {
        assert_eq!(WidgetId::next().origin(), None);
        assert_eq!(widget_origins_kept(), 0);
    }
}
