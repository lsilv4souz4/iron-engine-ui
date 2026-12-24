//! Per-thread values of Iron Engine UI behind one operating system key.
//!
//! **Depends on:** no other workspace crate.
//!
//! On Android the standard library gives each `thread_local!` static its own
//! `pthread` key, and bionic allows 128 keys per process, shared with the
//! system and every other library; past that the process aborts with "out of
//! TLS keys". [`thread_store!`] takes the same input as `thread_local!`, but
//! on Android every value lives in one per-thread table, so the whole library
//! holds a single key there.
//!
//! Where the limit does not exist (every other platform) a [`StoreKey`] is a
//! standard `thread_local!` underneath, with its direct access: the table
//! costs about 3 ns an access, the standard one under 1 ns, and the reactive
//! graph reads its state on every signal read. The `single-key` feature puts
//! the table on any platform, to test that path off Android.
//!
//! ```
//! use std::cell::Cell;
//!
//! iron_thread_store::thread_store! {
//!     static COUNTER: Cell<u32> = const { Cell::new(0) };
//! }
//!
//! COUNTER.set(COUNTER.get() + 1);
//! assert_eq!(COUNTER.get(), 1);
//! ```
//!
//! A value is created on its first use in a thread and dropped when the
//! thread ends. Once the thread has destroyed a value, [`StoreKey::with`]
//! gives its closure a fresh one that lives only for that call, so a
//! destructor that reaches another per-thread value does not abort the thread;
//! [`StoreKey::try_with`] reports [`AccessError`] instead.

#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::fmt;

#[cfg(any(target_os = "android", feature = "single-key"))]
mod table {
    use std::any::Any;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The next free slot, plus one (0 marks a key that has no slot yet).
    static NEXT_SLOT: AtomicUsize = AtomicUsize::new(1);

    /// A thread's values, by slot.
    pub(super) type Table = RefCell<Vec<Option<Rc<dyn Any>>>>;

    std::thread_local! {
        // The one operating system key of the library.
        pub(super) static TABLE: Table = const { RefCell::new(Vec::new()) };
    }

    // The table is the same for every type of value, so what reads and writes it
    // is written once here instead of once per type and per use.

    /// The slot of a key, given on its first use.
    fn slot_of(key: &AtomicUsize) -> usize {
        let current = key.load(Ordering::Relaxed);
        if current != 0 {
            return current - 1;
        }
        let fresh = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
        match key.compare_exchange(0, fresh, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => fresh - 1,
            Err(taken) => taken - 1,
        }
    }

    /// The slot of `key` and what this thread has in it; `None` once the table
    /// is gone.
    #[inline(never)]
    pub(super) fn find(key: &AtomicUsize) -> Option<(usize, Option<Rc<dyn Any>>)> {
        let slot = slot_of(key);
        TABLE
            .try_with(|table| table.borrow().get(slot).cloned().flatten())
            .ok()
            .map(|found| (slot, found))
    }

    /// Puts `made` in `slot` and returns what the slot holds: `made`, or the
    /// value a nested first use already put there. `None` once the table is gone.
    #[inline(never)]
    pub(super) fn keep(slot: usize, made: Rc<dyn Any>) -> Option<Rc<dyn Any>> {
        let (kept, spare) = TABLE
            .try_with(|table| {
                let mut table = table.borrow_mut();
                if table.len() <= slot {
                    table.resize(slot + 1, None);
                }
                match table.get_mut(slot) {
                    Some(Some(existing)) => (Some(Rc::clone(existing)), Some(made)),
                    Some(entry) => {
                        *entry = Some(Rc::clone(&made));
                        (Some(made), None)
                    }
                    None => (None, Some(made)),
                }
            })
            .ok()?;
        // Dropped outside the borrow: its destructor may use the table.
        drop(spare);
        kept
    }
}

/// Declares per-thread statics that share the library's single key on
/// Android and are standard thread-locals elsewhere.
///
/// The input is the one `thread_local!` takes: attributes, visibility,
/// `static NAME: Type = init;`, with `init` an expression or `const { … }`.
/// Each static is a [`StoreKey`].
#[macro_export]
macro_rules! thread_store {
    () => {};
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = const $init:block; $($rest:tt)*) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::__store_key!($t, const $init);
        $crate::thread_store!($($rest)*);
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = const $init:block) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::__store_key!($t, const $init);
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = $init:expr; $($rest:tt)*) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::__store_key!($t, $init);
        $crate::thread_store!($($rest)*);
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = $init:expr) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::__store_key!($t, $init);
    };
}

// What a key is made of is decided here, in this crate, so a crate that
// declares a key needs no feature of its own.

/// The key of one static: a slot of the table.
#[cfg(any(target_os = "android", feature = "single-key"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __store_key {
    ($t:ty, const $init:block) => {
        $crate::StoreKey::new(|| $init)
    };
    ($t:ty, $init:expr) => {
        $crate::StoreKey::new(|| $init)
    };
}

/// The key of one static: a standard thread-local of its own.
#[cfg(not(any(target_os = "android", feature = "single-key")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __store_key {
    ($t:ty, const $init:block) => {{
        ::std::thread_local! {
            static NATIVE: $t = const $init;
        }
        $crate::StoreKey::native(NATIVE, || $init)
    }};
    ($t:ty, $init:expr) => {{
        ::std::thread_local! {
            static NATIVE: $t = $init;
        }
        $crate::StoreKey::native(NATIVE, || $init)
    }};
}

/// The value is gone: its thread is ending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessError(());

impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the per-thread value was used while its thread was ending")
    }
}

impl std::error::Error for AccessError {}

/// A per-thread value declared with [`thread_store!`].
pub struct StoreKey<T: 'static> {
    init: fn() -> T,
    /// Slot in the thread table, plus one; 0 until the first use.
    #[cfg(any(target_os = "android", feature = "single-key"))]
    slot: std::sync::atomic::AtomicUsize,
    #[cfg(not(any(target_os = "android", feature = "single-key")))]
    native: std::thread::LocalKey<T>,
}

impl<T: 'static> fmt::Debug for StoreKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoreKey").finish_non_exhaustive()
    }
}

#[cfg(any(target_os = "android", feature = "single-key"))]
impl<T: 'static> StoreKey<T> {
    /// A key whose value starts as `init()` in each thread. Use
    /// [`thread_store!`] instead of calling this.
    #[doc(hidden)]
    pub const fn new(init: fn() -> T) -> Self {
        Self {
            init,
            slot: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The thread's value, created on first use; `None` once the table is gone.
    fn value(&'static self) -> Option<std::rc::Rc<T>> {
        let (slot, found) = table::find(&self.slot)?;
        match found {
            Some(any) => any.downcast::<T>().ok(),
            None => self.create(slot),
        }
    }

    /// First use in this thread. The initializer may use other per-thread
    /// values: no borrow is held while it runs.
    #[cold]
    #[inline(never)]
    fn create(&'static self, slot: usize) -> Option<std::rc::Rc<T>> {
        table::keep(slot, std::rc::Rc::new((self.init)()))?
            .downcast::<T>()
            .ok()
    }

    /// Runs `f` with this thread's value. While the thread is ending and its
    /// table is gone, `f` gets a fresh value that lives only for this call.
    pub fn with<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        // One call of `f`, so its code is in the program once.
        let value = match self.value() {
            Some(value) => value,
            None => std::rc::Rc::new((self.init)()),
        };
        f(&value)
    }

    /// Runs `f` with this thread's value, or reports that the thread is
    /// ending.
    pub fn try_with<R>(&'static self, f: impl FnOnce(&T) -> R) -> Result<R, AccessError> {
        self.value().map(|value| f(&value)).ok_or(AccessError(()))
    }
}

#[cfg(not(any(target_os = "android", feature = "single-key")))]
impl<T: 'static> StoreKey<T> {
    /// A key over the standard thread-local `native`, whose value starts as
    /// `init()` in each thread. Use [`thread_store!`] instead of calling this.
    #[doc(hidden)]
    pub const fn native(native: std::thread::LocalKey<T>, init: fn() -> T) -> Self {
        Self { init, native }
    }

    /// Runs `f` with this thread's value. Once the thread has destroyed it,
    /// `f` gets a fresh value that lives only for this call.
    #[inline]
    pub fn with<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        // Asked first: the standard `with` panics on a destroyed value, and
        // `try_with` would take `f` with it.
        if self.native.try_with(|_| ()).is_ok() {
            self.native.with(f)
        } else {
            f(&(self.init)())
        }
    }

    /// Runs `f` with this thread's value, or reports that the thread is
    /// ending.
    #[inline]
    pub fn try_with<R>(&'static self, f: impl FnOnce(&T) -> R) -> Result<R, AccessError> {
        self.native.try_with(f).map_err(|_| AccessError(()))
    }
}

impl<T: 'static> StoreKey<Cell<T>> {
    /// Sets the value.
    pub fn set(&'static self, value: T) {
        self.with(|cell| cell.set(value));
    }

    /// Replaces the value, returning the old one.
    pub fn replace(&'static self, value: T) -> T {
        self.with(|cell| cell.replace(value))
    }

    /// Takes the value, leaving `T::default()`.
    pub fn take(&'static self) -> T
    where
        T: Default,
    {
        self.with(Cell::take)
    }
}

impl<T: Copy + 'static> StoreKey<Cell<T>> {
    /// A copy of the value.
    pub fn get(&'static self) -> T {
        self.with(Cell::get)
    }
}

impl<T: 'static> StoreKey<RefCell<T>> {
    /// Runs `f` with a shared borrow of the value.
    pub fn with_borrow<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        self.with(|cell| f(&cell.borrow()))
    }

    /// Runs `f` with a mutable borrow of the value.
    pub fn with_borrow_mut<R>(&'static self, f: impl FnOnce(&mut T) -> R) -> R {
        self.with(|cell| f(&mut cell.borrow_mut()))
    }

    /// Sets the value.
    pub fn set(&'static self, value: T) {
        self.with(|cell| *cell.borrow_mut() = value);
    }

    /// Replaces the value, returning the old one.
    pub fn replace(&'static self, value: T) -> T {
        self.with(|cell| cell.replace(value))
    }

    /// Takes the value, leaving `T::default()`.
    pub fn take(&'static self) -> T
    where
        T: Default,
    {
        self.with(RefCell::take)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    thread_store! {
        static A: Cell<u32> = const { Cell::new(1) };
        static B: RefCell<Vec<u32>> = RefCell::new(vec![A.get()]);
        pub(crate) static C: Cell<u8> = Cell::new(0)
    }

    #[test]
    fn values_start_from_their_initializer_and_keep_changes() {
        assert_eq!(A.get(), 1);
        A.set(5);
        assert_eq!(A.replace(6), 5);
        assert_eq!(A.take(), 6);
        assert_eq!(A.get(), 0);
        C.set(3);
        assert_eq!(C.get(), 3);
    }

    #[test]
    fn an_initializer_can_read_another_value() {
        B.with_borrow_mut(|values| values.push(2));
        assert_eq!(B.with_borrow(|values| values.len()), 2);
        assert_eq!(B.take().len(), 2);
        assert!(B.with_borrow(Vec::is_empty));
    }

    #[test]
    fn each_thread_has_its_own_value() {
        A.set(40);
        let other = std::thread::spawn(|| A.get()).join();
        assert!(matches!(other, Ok(1)));
        assert_eq!(A.get(), 40);
    }

    thread_store! {
        static DROPS: Cell<u32> = const { Cell::new(0) };
        static OUTER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
    }

    static SEEN_AT_EXIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    struct Recorder;

    impl Drop for Recorder {
        fn drop(&mut self) {
            // Reaches another value while the thread is ending: must not abort.
            DROPS.with(|drops| drops.set(drops.get() + 1));
            SEEN_AT_EXIT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn a_destructor_at_thread_exit_can_use_another_value() {
        let joined = std::thread::spawn(|| {
            OUTER.set(Some(Recorder));
            DROPS.set(7);
        })
        .join();
        assert!(joined.is_ok());
        assert_eq!(SEEN_AT_EXIT.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[cfg(any(target_os = "android", feature = "single-key"))]
    #[test]
    fn the_whole_store_uses_one_key() {
        // Many keys, one std thread-local behind them.
        thread_store! {
            static K0: Cell<u8> = const { Cell::new(0) };
            static K1: Cell<u8> = const { Cell::new(1) };
            static K2: Cell<u8> = const { Cell::new(2) };
        }
        assert_eq!(K0.get() + K1.get() + K2.get(), 3);
        let slots = super::table::TABLE.with(|table| table.borrow().len());
        assert!(slots >= 3);
    }

    thread_store! {
        static LIST: RefCell<Vec<u32>> = RefCell::new(vec![4, 9]);
        static NUMBER: Cell<u32> = const { Cell::new(12) };
        static PROBE: RefCell<Probe> = const { RefCell::new(Probe { armed: false, number: 3 }) };
    }

    #[test]
    fn every_access_of_a_list_reaches_the_same_value() {
        assert_eq!(LIST.with_borrow(Vec::clone), [4, 9]);
        LIST.set(vec![7]);
        assert_eq!(LIST.with_borrow(Vec::clone), [7]);
        assert_eq!(LIST.replace(vec![1, 2, 3]), [7]);
        let pushed = LIST.with_borrow_mut(|list| {
            list.push(5);
            list.len()
        });
        assert_eq!(pushed, 4);
        assert_eq!(LIST.with(|list| list.borrow().clone()), [1, 2, 3, 5]);
        assert_eq!(LIST.take(), [1, 2, 3, 5]);
        assert_eq!(LIST.with_borrow(Vec::len), 0);
    }

    #[test]
    fn try_with_gives_the_value_of_a_living_thread() {
        assert_eq!(NUMBER.try_with(Cell::get), Ok(12));
        NUMBER.set(30);
        assert_eq!(NUMBER.try_with(Cell::get), Ok(30));
        assert_eq!(NUMBER.with(Cell::get), 30);
    }

    /// What an armed [`Probe`] saw of its own key while its thread ended: 1
    /// when `try_with` refused, and the number `with` gave.
    static REFUSED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static GIVEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    struct Probe {
        armed: bool,
        number: u32,
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            if self.armed {
                let refused = PROBE.try_with(|_| ()).is_err();
                let given = PROBE.with_borrow(|probe| probe.number);
                REFUSED.store(refused.into(), std::sync::atomic::Ordering::SeqCst);
                GIVEN.store(given, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    #[test]
    fn a_destroyed_value_is_refused_by_try_with_and_made_anew_by_with() {
        let joined = std::thread::spawn(|| {
            PROBE.with_borrow_mut(|probe| {
                probe.armed = true;
                probe.number = 8;
            });
        })
        .join();
        assert!(joined.is_ok());
        assert_eq!(REFUSED.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(GIVEN.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[test]
    fn a_key_and_its_error_describe_themselves() {
        assert_eq!(format!("{NUMBER:?}"), "StoreKey { .. }");
        assert_eq!(
            super::AccessError(()).to_string(),
            "the per-thread value was used while its thread was ending"
        );
    }

    /// The table is compiled on Android and with the `single-key` feature
    /// only, and so are its tests.
    #[cfg(any(target_os = "android", feature = "single-key"))]
    mod table {
        use crate::table::{find, keep, TABLE};
        use std::any::Any;
        use std::cell::Cell;
        use std::rc::Rc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        fn number(value: Option<Rc<dyn Any>>) -> Option<u32> {
            value?.downcast::<u32>().ok().map(|n| *n)
        }

        #[test]
        fn a_key_gets_one_slot_of_its_own_on_first_use() {
            let (a, b) = (AtomicUsize::new(0), AtomicUsize::new(0));
            let slot = |key: &AtomicUsize| find(key).map(|(slot, _)| slot);
            let (first, second) = (slot(&a), slot(&b));
            assert!(first.is_some() && second.is_some());
            assert_ne!(first, second);
            assert_eq!((slot(&a), slot(&b)), (first, second));
            // The key keeps its slot plus one: 0 means it has none.
            assert_eq!(first, Some(a.load(Ordering::Relaxed) - 1));
            assert_eq!(slot(&AtomicUsize::new(8)), Some(7));
        }

        /// Threads that use a key for the first time together agree on its
        /// slot. Many keys, so that some first uses do collide.
        #[test]
        fn threads_that_race_for_a_key_agree_on_its_slot() {
            const KEYS: usize = 5000;
            let keys: Vec<_> = (0..KEYS).map(|_| AtomicUsize::new(0)).collect();
            let start = std::sync::Barrier::new(4);
            let seen: Vec<Vec<_>> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..4)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            let slot = |key| find(key).map(|(slot, _)| slot);
                            keys.iter().map(slot).collect::<Vec<_>>()
                        })
                    })
                    .collect();
                threads.into_iter().filter_map(|t| t.join().ok()).collect()
            });
            assert_eq!(seen.len(), 4);
            for slots in &seen {
                assert_eq!(slots, &seen[0]);
            }
            let mut distinct = seen[0].clone();
            distinct.sort_unstable();
            distinct.dedup();
            assert_eq!(distinct.len(), KEYS);
        }

        #[test]
        fn a_slot_keeps_the_first_value_put_in_it() {
            // Slots far above the ones the other keys of this thread get.
            let key = AtomicUsize::new(901);
            assert_eq!(
                find(&key).map(|(slot, v)| (slot, number(v))),
                Some((900, None))
            );
            assert_eq!(number(keep(900, Rc::new(5_u32))), Some(5));
            assert_eq!(TABLE.with(|table| table.borrow().len()), 901);
            assert_eq!(number(keep(900, Rc::new(6_u32))), Some(5));
            assert_eq!(
                find(&key).map(|(slot, v)| (slot, number(v))),
                Some((900, Some(5)))
            );
            // A lower slot is filled without losing the others.
            assert_eq!(number(keep(850, Rc::new(7_u32))), Some(7));
            assert_eq!(TABLE.with(|table| table.borrow().len()), 901);
            assert_eq!(number(find(&key).and_then(|(_, v)| v)), Some(5));
        }

        #[test]
        fn the_values_of_a_thread_are_not_seen_by_another() {
            let key = AtomicUsize::new(951);
            assert_eq!(number(keep(950, Rc::new(5_u32))), Some(5));
            let other = std::thread::scope(|scope| {
                scope
                    .spawn(|| find(&key).map(|(slot, v)| (slot, v.is_some())))
                    .join()
            });
            assert!(matches!(other, Ok(Some((950, false)))));
        }

        thread_store! {
            static DROPPED: Cell<u32> = const { Cell::new(0) };
        }

        /// The refused value is dropped after the table is let go: its
        /// destructor may use another per-thread value.
        #[test]
        fn a_refused_value_can_use_the_table_while_it_is_dropped() {
            struct Counts;
            impl Drop for Counts {
                fn drop(&mut self) {
                    DROPPED.set(DROPPED.get() + 1);
                }
            }
            assert!(keep(970, Rc::new(Counts)).is_some());
            assert_eq!(DROPPED.get(), 0);
            assert!(keep(970, Rc::new(Counts)).is_some());
            assert_eq!(DROPPED.get(), 1);
        }
    }
}
