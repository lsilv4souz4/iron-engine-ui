//! Per-thread values of Iron Engine UI behind one operating system key.
//!
//! **Depends on:** no other workspace crate.
//!
//! On Android the standard library gives each `thread_local!` static its own
//! `pthread` key, and bionic allows 128 keys per process, shared with the
//! system and every other library; past that the process aborts with "out of
//! TLS keys". [`thread_store!`] takes the same input as `thread_local!`, but
//! every value lives in one per-thread table, so the whole library holds a
//! single key on every platform.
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
//! thread ends. While the thread's table is being destroyed, [`StoreKey::with`]
//! gives its closure a fresh value that lives only for that call, so a
//! destructor that reaches another per-thread value does not abort the thread;
//! [`StoreKey::try_with`] reports [`AccessError`] instead.

#![forbid(unsafe_code)]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The next free slot, plus one (0 marks a key that has no slot yet).
static NEXT_SLOT: AtomicUsize = AtomicUsize::new(1);

/// A thread's values, by slot.
type Table = RefCell<Vec<Option<Rc<dyn Any>>>>;

std::thread_local! {
    // The one operating system key of the library.
    static TABLE: Table = const { RefCell::new(Vec::new()) };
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
fn find(key: &AtomicUsize) -> Option<(usize, Option<Rc<dyn Any>>)> {
    let slot = slot_of(key);
    TABLE
        .try_with(|table| table.borrow().get(slot).cloned().flatten())
        .ok()
        .map(|found| (slot, found))
}

/// Puts `made` in `slot` and returns what the slot holds: `made`, or the
/// value a nested first use already put there. `None` once the table is gone.
#[inline(never)]
fn keep(slot: usize, made: Rc<dyn Any>) -> Option<Rc<dyn Any>> {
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

/// Declares per-thread statics that share the library's single key.
///
/// The input is the one `thread_local!` takes: attributes, visibility,
/// `static NAME: Type = init;`, with `init` an expression or `const { … }`.
/// Each static is a [`StoreKey`].
#[macro_export]
macro_rules! thread_store {
    () => {};
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = const $init:block; $($rest:tt)*) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::StoreKey::new(|| $init);
        $crate::thread_store!($($rest)*);
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = const $init:block) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::StoreKey::new(|| $init);
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = $init:expr; $($rest:tt)*) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::StoreKey::new(|| $init);
        $crate::thread_store!($($rest)*);
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident : $t:ty = $init:expr) => {
        $(#[$attr])* $vis static $name: $crate::StoreKey<$t> = $crate::StoreKey::new(|| $init);
    };
}

/// The thread's table is gone: the thread is ending.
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
    slot: AtomicUsize,
}

impl<T: 'static> fmt::Debug for StoreKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoreKey")
            .field("slot", &self.slot.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl<T: 'static> StoreKey<T> {
    /// A key whose value starts as `init()` in each thread. Use
    /// [`thread_store!`] instead of calling this.
    #[doc(hidden)]
    pub const fn new(init: fn() -> T) -> Self {
        Self {
            init,
            slot: AtomicUsize::new(0),
        }
    }

    /// The thread's value, created on first use; `None` once the table is gone.
    fn value(&'static self) -> Option<Rc<T>> {
        let (slot, found) = find(&self.slot)?;
        match found {
            Some(any) => any.downcast::<T>().ok(),
            None => self.create(slot),
        }
    }

    /// First use in this thread. The initializer may use other per-thread
    /// values: no borrow is held while it runs.
    #[cold]
    #[inline(never)]
    fn create(&'static self, slot: usize) -> Option<Rc<T>> {
        keep(slot, Rc::new((self.init)()))?.downcast::<T>().ok()
    }

    /// Runs `f` with this thread's value. While the thread is ending and its
    /// table is gone, `f` gets a fresh value that lives only for this call.
    pub fn with<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        // One call of `f`, so its code is in the program once.
        let value = match self.value() {
            Some(value) => value,
            None => Rc::new((self.init)()),
        };
        f(&value)
    }

    /// Runs `f` with this thread's value, or reports that the thread is
    /// ending.
    pub fn try_with<R>(&'static self, f: impl FnOnce(&T) -> R) -> Result<R, AccessError> {
        self.value().map(|value| f(&value)).ok_or(AccessError(()))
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
    use super::*;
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
            SEEN_AT_EXIT.fetch_add(1, Ordering::SeqCst);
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
        assert_eq!(SEEN_AT_EXIT.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_whole_store_uses_one_key() {
        // Many keys, one std thread-local behind them.
        thread_store! {
            static K0: Cell<u8> = const { Cell::new(0) };
            static K1: Cell<u8> = const { Cell::new(1) };
            static K2: Cell<u8> = const { Cell::new(2) };
        }
        assert_eq!(K0.get() + K1.get() + K2.get(), 3);
        let slots = TABLE.with(|table| table.borrow().len());
        assert!(slots >= 3);
    }
}
